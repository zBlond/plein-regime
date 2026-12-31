//! État du PC : mises à jour, pilotes, sécurité, disque, redémarrage.
//!
//! Regarder ne change rien : les mises à jour en attente viennent
//! de la dernière recherche faite par Windows. Seule la liste des applis à mettre à jour passe
//! par Internet : c'est winget, l'outil de Microsoft, qui la demande. Sur demande, `repair` installe ce que Windows
//! propose, avec l'outil de Windows lui-même. Chaque pilote est vérifié, et l'ancien revient
//! s'il casse quelque chose (voir `drivers`). Les micrologiciels (BIOS) et les changements de
//! version de Windows sont laissés de côté : là, le risque dépasse le gain.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{SysAllocString, SysFreeString, SysStringLen};
use windows_sys::Win32::System::Com::{CLSIDFromProgID, CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::SecurityCenter::*;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

use crate::config::log;
use crate::drivers::{self, Device, Offer, Pulse};
use crate::engine::gb;
use crate::langue::{anglais, mot};
use crate::store::{self, Outcome, Upgrade};
use crate::wear;
use crate::win::{self, wide};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Good,
    /// Rien de cassé, mais bon à savoir.
    Hint,
    /// À régler.
    Bad,
    /// Windows n'a pas répondu, ou la recherche n'est pas finie.
    Unknown,
}

#[derive(Clone, Debug)]
pub struct Check {
    pub title: &'static str,
    pub level: Level,
    pub text: String,
    /// Page à ouvrir pour le régler à la main : nom du bouton, cible, options.
    pub open: Option<(&'static str, String, &'static str)>,
}

impl Check {
    fn new(title: &'static str, level: Level, text: impl Into<String>) -> Check {
        Check { title, level, text: text.into(), open: None }
    }
    fn silent(title: &'static str) -> Check {
        Check::new(title, Level::Unknown, mot("Windows n'a pas répondu.", "Windows did not answer."))
    }
    fn offline(title: &'static str) -> Check {
        Check::new(title, Level::Unknown, mot("Pas d'Internet : à revérifier.", "No Internet: to check again."))
    }
    fn open(mut self, name: &'static str, target: impl Into<String>, args: &'static str) -> Check {
        self.open = Some((name, target.into(), args));
        self
    }
}

/// Ce que « Tout régler » peut faire tout seul.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Todo {
    pub updates: usize,
    /// Appareils en panne, pour lesquels chercher un pilote.
    pub devices: Vec<String>,
    /// Appareils qui marchent, mais dont le pilote a une nouvelle version.
    pub drivers: Vec<String>,
    pub apps: Vec<Upgrade>,
    /// Fichiers temporaires à supprimer, en octets.
    pub temp: u64,
}

impl Todo {
    pub fn is_empty(&self) -> bool {
        *self == Todo::default()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub checks: Vec<Check>,
    pub todo: Todo,
    /// Pas d'Internet : les mises à jour n'ont pas pu être demandées.
    pub offline: bool,
}

const UPDATES: &str = "ms-settings:windowsupdate";

fn see() -> &'static str {
    mot("Ouvrir", "Open")
}

/// Regarde tout. `tried` : une réparation vient d'être tentée, on ne la repropose pas pour un
/// appareil resté en panne. Peut prendre plusieurs secondes.
pub fn look(tried: bool) -> Report {
    #[cfg(feature = "demo")]
    if std::env::var("PR_ETAT").is_ok() {
        return false_report(tried);
    }
    let mut todo = Todo::default();
    // Sans Internet, Windows et winget répondent avec ce qu'ils ont gardé : une vieille réponse
    // passerait pour celle du jour, et rien ne pourrait s'installer.
    let offline = !internet();
    // Les deux recherches longues se font en même temps.
    let apps = (!offline).then(|| std::thread::spawn(store::upgrades));
    let (disk, temp) = disk();
    todo.temp = temp;
    let all = drivers::present();
    let faulty = all.as_ref().map(|l| names(l.iter().filter(|d| d.broken())));
    let (updates, n, newer) = updates(all.as_deref().unwrap_or_default(), offline);
    todo.updates = n;
    if !tried {
        todo.devices = faulty.clone().unwrap_or_default();
        todo.drivers = newer;
    }
    let apps = apps.and_then(|a| a.join().ok().flatten());
    let app = if offline { Check::offline(mot("Applis", "Apps")) } else { applis(apps.as_deref(), tried) };
    if !tried {
        todo.apps = apps.unwrap_or_default();
    }
    let last = wear::battery().map_or_else(restart, battery);
    Report { checks: vec![updates, app, devices(faulty, &todo.drivers, tried), security(), disk, last], todo, offline }
}

/// Noms des appareils, sans doublon.
fn names<'a>(l: impl Iterator<Item = &'a Device>) -> Vec<String> {
    let mut l: Vec<String> = l.map(|d| d.name.clone()).collect();
    l.sort();
    l.dedup();
    l
}

/// Un PC qui a besoin de tout, pour les captures de test.
#[cfg(feature = "demo")]
fn false_report(tried: bool) -> Report {
    std::thread::sleep(Duration::from_secs(1));
    let l = vec!["Contrôleur Ethernet".to_string()];
    let bad = |t, x: &str| Check::new(t, Level::Bad, x);
    let apps = store::examples();
    let mut checks = vec![
        if tried { Check::new(mot("Mises à jour", "Updates"), Level::Bad, mot("Redémarre le PC pour finir la dernière.", "Restart the PC to finish the last one.")).open(see(), UPDATES, "") } else { bad(mot("Mises à jour", "Updates"), mot("2 mises à jour de Windows attendent.", "2 Windows updates are waiting.")) },
        applis(Some(&apps), tried),
        devices(Some(l.clone()), &[], tried),
        Check::new(mot("Sécurité", "Security"), Level::Good, mot("Antivirus et pare-feu actifs.", "Antivirus and firewall on.")),
        bad(mot("Disque", "Drive"), &dire!("{} de fichiers temporaires à supprimer.", "{} of temporary files to delete.", gb(6 << 30))),
        battery(54),
    ];
    if std::env::var("PR_RESEAU").is_ok() && !internet() {
        checks[0] = Check::offline(checks[0].title);
        checks[1] = Check::offline(checks[1].title);
        return Report { checks, todo: Todo { temp: 6 << 30, ..Default::default() }, offline: true };
    }
    Report { checks, todo: if tried { Todo::default() } else { Todo { updates: 2, devices: l, drivers: vec!["Intel(R) Wi-Fi 6 AX201 160MHz".into(), "Realtek(R) Audio".into()], apps, temp: 6 << 30 } }, offline: false }
}

// ───────────────────────── Mises à jour ─────────────────────────

/// Le temps d'un travail avec les objets de Windows.
struct Com(bool);

impl Com {
    fn start() -> Com {
        Com(unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) } >= 0)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Au-delà de ce nombre de jours, un redémarrage aide.
const LONG: u64 = 7;

/// Mises à jour qui comptent, puis pilotes. Les facultatives restent au choix, dans Windows.
const SOFTWARE: &str = "IsInstalled=0 and IsHidden=0 and Type='Software' and BrowseOnly=0";
const DRIVERS: &str = "IsInstalled=0 and IsHidden=0 and Type='Driver'";
/// Famille des nouvelles versions de Windows. Elles prennent une heure et changent tout : le
/// choix se fait dans la page de Windows.
const UPGRADES: &str = "3689bdc8-b205-4af4-8d4a-a63924c5e9d5";

/// Une mise à jour installée attend-elle un redémarrage ?
fn reboot_wanted() -> bool {
    Object::create("Microsoft.Update.SystemInfo").and_then(|o| o.get("RebootRequired")?.flag()) == Some(true)
}

/// Les mises à jour de Windows, leur nombre, et les appareils qui ont un nouveau pilote.
fn updates(all: &[Device], offline: bool) -> (Check, usize, Vec<String>) {
    let title = mot("Mises à jour", "Updates");
    let _com = Com::start();
    if reboot_wanted() {
        return (Check::new(title, Level::Bad, mot("Redémarre le PC pour finir la dernière.", "Restart the PC to finish the last one.")).open(see(), UPDATES, ""), 0, vec![]);
    }
    if offline {
        return (Check::offline(title), 0, vec![]);
    }
    let Some(session) = Object::create("Microsoft.Update.Session") else { return (Check::silent(title).open(see(), UPDATES, ""), 0, vec![]) };
    let Some(l) = search(&session, false, SOFTWARE) else { return (Check::silent(title).open(see(), UPDATES, ""), 0, vec![]) };
    let n = l.iter().filter(|u| wanted(u)).count();
    let days = win::uptime().as_secs() / 86_400;
    let c = match n {
        // Éteindre le PC ne suffit pas : Windows le met en veille profonde.
        0 if days >= LONG => Check::new(title, Level::Hint, dire!("À jour, mais pas redémarré depuis {days} jours.", "Up to date, but not restarted for {days} days.")),
        0 => Check::new(title, Level::Good, mot("Windows est à jour.", "Windows is up to date.")),
        1 => Check::new(title, Level::Bad, mot("Une mise à jour de Windows attend.", "One Windows update is waiting.")),
        n => Check::new(title, Level::Bad, dire!("{n} mises à jour de Windows attendent.", "{n} Windows updates are waiting.")),
    };
    let new = search(&session, false, DRIVERS).unwrap_or_default();
    let new = names(new.iter().filter_map(|u| drivers::target(&offer(u), all)).filter(|d| !d.broken()));
    (c, n, new)
}

/// Ce que Windows propose. Hors ligne : ce qu'il sait déjà, sans aller le redemander.
fn search(session: &Object, online: bool, criteria: &str) -> Option<Vec<Object>> {
    let searcher = session.object("CreateUpdateSearcher", METHOD, &[])?;
    searcher.put("Online", Value::bool(online)).then_some(())?;
    let list = searcher.object("Search", METHOD, &[Value::text(criteria)])?.object("Updates", GET, &[])?;
    let n = list.get("Count")?.int()?;
    (0..n).map(|i| list.object("Item", GET, &[Value::int32(i)])).collect()
}

fn name(update: &Object) -> String {
    update.get("Title").and_then(|t| t.string()).unwrap_or_default()
}

/// Une mise à jour à installer sans rien demander de plus.
fn wanted(u: &Object) -> bool {
    // La base de l'antivirus change plusieurs fois par jour et s'installe seule.
    let own = name(u).contains("KB2267602");
    let upgrade = (|| {
        let l = u.object("Categories", GET, &[])?;
        let n = l.get("Count")?.int()?;
        Some((0..n).any(|i| l.object("Item", GET, &[Value::int32(i)]).and_then(|c| c.get("CategoryID")?.string()).is_some_and(|id| id.eq_ignore_ascii_case(UPGRADES))))
    })();
    !own && upgrade == Some(false)
}

fn offer(u: &Object) -> Offer {
    let text = |n| u.get(n).and_then(|v| v.string()).unwrap_or_default();
    Offer { class: text("DriverClass"), hardware: text("DriverHardwareID"), date: u.get("DriverVerDate").and_then(|v| v.day()) }
}

/// Le PC a-t-il Internet ? Windows le sait déjà : rien n'est envoyé.
pub fn internet() -> bool {
    // Pour les tests : Internet marche tant que ce fichier existe.
    #[cfg(feature = "demo")]
    if let Ok(f) = std::env::var("PR_RESEAU") {
        return Path::new(&f).exists();
    }
    const NETWORKS: GUID = GUID::from_u128(0xdcb00c01_570f_4a9b_8d69_199fdba5723b);
    let _com = Com::start();
    Object::of(&NETWORKS).and_then(|o| o.get("IsConnectedToInternet")?.flag()) == Some(true)
}

/// Ce qu'une réparation a donné.
#[derive(Clone, Debug, Default)]
pub struct Done {
    pub installed: usize,
    pub failed: Vec<String>,
    pub freed: u64,
    pub reboot: bool,
    pub drivers: usize,
    /// Pilotes remis comme avant, et pourquoi.
    pub undone: Vec<(String, &'static str)>,
    pub apps: usize,
    pub apps_failed: Vec<String>,
    /// Windows n'a pas pu créer de point de restauration.
    pub no_way_back: bool,
    /// Windows n'a pas répondu à la recherche.
    pub offline: bool,
}

impl Done {
    /// Le résultat, en une ou deux phrases.
    pub fn say(&self) -> String {
        let mut l: Vec<String> = vec![];
        if self.offline {
            l.push(mot("Connexion impossible : vérifie Internet.", "No connection: check your Internet.").into());
        }
        match self.installed {
            0 => {}
            1 => l.push(mot("Une mise à jour installée.", "One update installed.").into()),
            n => l.push(dire!("{n} mises à jour installées.", "{n} updates installed.")),
        }
        match self.drivers {
            0 => {}
            1 => l.push(mot("Un pilote installé et vérifié.", "One driver installed and checked.").into()),
            n => l.push(dire!("{n} pilotes installés et vérifiés.", "{n} drivers installed and checked.")),
        }
        for (n, why) in &self.undone {
            l.push(dire!("Ancien pilote remis pour {n} : {why}.", "Previous driver put back for {n}: {why}."));
        }
        if !self.failed.is_empty() {
            l.push(dire!("{} à faire dans la page de Windows.", "{} to do on the Windows page.", self.failed.len()));
        }
        match self.apps {
            0 => {}
            1 => l.push(mot("Une appli mise à jour.", "One app updated.").into()),
            n => l.push(dire!("{n} applis mises à jour.", "{n} apps updated.")),
        }
        if !self.apps_failed.is_empty() {
            l.push(dire!("À mettre à jour depuis l'appli elle-même : {}.", "To update from the app itself: {}.", self.apps_failed.join(", ")));
        }
        if self.freed > 0 {
            l.push(dire!("{} libérés sur le disque.", "{} freed on the drive.", gb(self.freed)));
        }
        if self.no_way_back && self.installed + self.drivers > 0 {
            l.push(mot("Sans point de restauration : la protection de Windows est coupée.", "Without a restore point: Windows protection is off.").into());
        }
        if self.reboot {
            l.push(if self.drivers > 0 { mot("Redémarre le PC, puis rouvre l'appli : elle vérifiera les pilotes.", "Restart the PC, then reopen the app: it will check the drivers.") } else { mot("Redémarre le PC pour finir.", "Restart the PC to finish.") }.into());
        }
        if l.is_empty() {
            l.push(mot("Windows n'a rien trouvé de plus à installer.", "Windows found nothing more to install.").into());
        }
        l.join(" ")
    }
}

static BUSY: AtomicBool = AtomicBool::new(false);

/// Une réparation est-elle en cours ? Ni boost, ni fermeture avant la fin.
pub fn busy() -> bool {
    BUSY.load(Ordering::Relaxed)
}

/// Fait tout ce que `todo` annonce. `say` reçoit l'étape en cours.
pub fn repair(todo: &Todo, say: impl Fn(String)) -> Done {
    BUSY.store(true, Ordering::Relaxed);
    let d = work(todo, say);
    BUSY.store(false, Ordering::Relaxed);
    d
}

/// Remet les anciens pilotes. Rend ceux que Windows a refusés.
pub fn put_back() -> Vec<String> {
    BUSY.store(true, Ordering::Relaxed);
    let _com = Com::start();
    let failed = drivers::Book::load().undo_all();
    BUSY.store(false, Ordering::Relaxed);
    failed
}

fn work(todo: &Todo, say: impl Fn(String)) -> Done {
    let mut d = Done::default();
    // Demandé dans ce fil : Windows l'oublie quand il se termine.
    win::stay_awake(true);
    #[cfg(feature = "demo")]
    if std::env::var("PR_ETAT").is_ok() {
        for i in 1..=3 {
            say(dire!("Installation {i} sur 3 : 2026-12 Mise à jour cumulative pour Windows 11 (KB5072033)", "Installing {i} of 3: 2026-12 Cumulative Update for Windows 11 (KB5072033)"));
            std::thread::sleep(Duration::from_secs(3));
        }
        return Done { installed: 3, freed: todo.temp, reboot: true, ..d };
    }
    if todo.temp > 0 {
        say(mot("Suppression des fichiers temporaires…", "Deleting temporary files…").into());
        d.freed = temp_dir().map_or(0, |t| sweep(&t, SystemTime::now(), true));
        log(&format!("état du PC : {} de fichiers temporaires supprimés", gb(d.freed)));
    }
    for (i, a) in todo.apps.iter().enumerate() {
        say(dire!("Appli {} sur {} : {}", "App {} of {}: {}", i + 1, todo.apps.len(), a.name));
        match store::upgrade(a) {
            // Coupé en route : ce n'est pas l'appli qui refuse.
            Outcome::Failed if !internet() => {
                d.offline = true;
                break;
            }
            Outcome::Failed => d.apps_failed.push(a.name.clone()),
            o => {
                d.apps += 1;
                d.reboot |= o == Outcome::Reboot;
            }
        }
    }
    let devices = !todo.devices.is_empty() || !todo.drivers.is_empty();
    if todo.updates == 0 && !devices {
        return d;
    }
    let _com = Com::start();
    say(mot("Recherche auprès de Microsoft…", "Asking Microsoft…").into());
    let Some(session) = Object::create("Microsoft.Update.Session") else {
        d.offline = true;
        return d;
    };
    let mut list = vec![];
    if todo.updates > 0 {
        match search(&session, true, SOFTWARE) {
            Some(l) => list.extend(l.into_iter().filter(wanted)),
            None => d.offline = true,
        }
    }
    // Un appareil en panne, ou un de ceux que la personne a laissés cochés.
    let mine = |u: &Object, all: &[Device]| drivers::target(&offer(u), all).filter(|t| t.broken() || todo.drivers.contains(&t.name)).cloned();
    let mut pilots = vec![];
    if devices {
        let all = drivers::present().unwrap_or_default();
        match search(&session, true, DRIVERS) {
            Some(l) => pilots.extend(l.into_iter().filter(|u| mine(u, &all).is_some())),
            None => d.offline = true,
        }
    }
    if list.is_empty() && pilots.is_empty() {
        return d;
    }
    say(mot("Création d'un point de restauration…", "Creating a restore point…").into());
    d.no_way_back = !restore_point();
    log(&format!("état du PC : {} mises à jour et {} pilotes à installer, point de restauration {}", list.len(), pilots.len(), if d.no_way_back { "refusé" } else { "créé" }));
    let total = list.len() + pilots.len();
    let mut book = drivers::Book::load();
    for (i, u) in pilots.iter().enumerate() {
        // Un pilote déjà posé a pu servir à deux appareils : on regarde de nouveau.
        let Some(t) = mine(u, &drivers::present().unwrap_or_default()) else { continue };
        say(dire!("Pilote {} sur {total} : {}", "Driver {} of {total}: {}", i + 1, t.name));
        let before = Pulse::take();
        book.add(&t, &before);
        match install(&session, u) {
            Some((true, true)) => {
                // Vérifié à la prochaine ouverture de l'appli, une fois le PC redémarré.
                d.drivers += 1;
                d.reboot = true;
                log(&format!("  pilote posé, à vérifier après le redémarrage : {}", t.name));
            }
            Some((true, false)) => {
                say(dire!("Vérification : {}", "Checking: {}", t.name));
                match before.check() {
                    None => {
                        book.trust();
                        d.drivers += 1;
                        log(&format!("  pilote installé et vérifié : {}", t.name));
                    }
                    Some(why) => {
                        say(dire!("Retour à l'ancien pilote : {}", "Going back to the previous driver: {}", t.name));
                        log(&format!("  pilote de {} : {why}", t.name));
                        if book.undo_last() {
                            d.undone.push((t.name, why));
                        } else {
                            d.failed.push(t.name);
                        }
                    }
                }
            }
            r => {
                book.forget_last();
                log(&format!("  pilote non installé : {} {}", t.name, if r.is_some() { "(échec)" } else { "(à faire dans Windows)" }));
                d.failed.push(t.name);
            }
        }
    }
    for (i, u) in list.iter().enumerate().map(|(i, u)| (i + pilots.len(), u)) {
        let n = name(u);
        say(if total == 1 { dire!("Installation : {n}", "Installing: {n}") } else { dire!("Installation {} sur {total} : {n}", "Installing {} of {total}: {n}", i + 1) });
        match install(&session, u) {
            Some((true, reboot)) => {
                d.installed += 1;
                d.reboot |= reboot;
                log(&format!("  installée : {n}"));
            }
            r => {
                log(&format!("  non installée : {n} {}", if r.is_some() { "(échec)" } else { "(à faire dans Windows)" }));
                d.failed.push(n);
            }
        }
    }
    d
}

/// Télécharge et installe une mise à jour, avec l'outil de Windows. Rend si elle est installée
/// et si elle veut un redémarrage. Rien : elle demande quelque chose à l'utilisateur, à lui de
/// répondre dans Windows.
fn install(session: &Object, u: &Object) -> Option<(bool, bool)> {
    let asks = u.object("InstallationBehavior", GET, &[]).and_then(|b| b.get("CanRequestUserInput")?.flag()).unwrap_or(false);
    // Un contrat à accepter l'est par la personne, pas par l'appli.
    if asks || u.get("EulaAccepted")?.flag() != Some(true) {
        return None;
    }
    let list = Object::create("Microsoft.Update.UpdateColl")?;
    list.call("Add", METHOD, &[u.value()])?;
    // 2 : réussi. 3 : réussi, avec des avertissements.
    let fine = |r: &Object| r.get("ResultCode").and_then(|c| c.int()).is_some_and(|c| c == 2 || c == 3);
    if u.get("IsDownloaded")?.flag() != Some(true) {
        let get = session.object("CreateUpdateDownloader", METHOD, &[])?;
        get.put("Updates", list.value()).then_some(())?;
        if !get.object("Download", METHOD, &[]).is_some_and(|r| fine(&r)) {
            return Some((false, false));
        }
    }
    let put = session.object("CreateUpdateInstaller", METHOD, &[])?;
    put.put("Updates", list.value()).then_some(())?;
    let r = put.object("Install", METHOD, &[]);
    let reboot = r.as_ref().and_then(|r| r.get("RebootRequired")?.flag()) == Some(true);
    Some((r.is_some_and(|r| fine(&r)), reboot))
}

/// Demande à Windows un point de restauration. Refusé si la protection du système est coupée.
fn restore_point() -> bool {
    #[repr(C, packed)]
    struct Info {
        event: u32,
        kind: u32,
        number: i64,
        text: [u16; 256],
    }
    #[repr(C, packed)]
    struct Status {
        code: u32,
        number: i64,
    }
    const BEGIN: u32 = 100;
    const END: u32 = 101;
    const DRIVER: u32 = 10;
    let Some(f) = win::system("srclient.dll", c"SRSetRestorePointW") else { return false };
    let set: unsafe extern "system" fn(*const Info, *mut Status) -> i32 = unsafe { std::mem::transmute(f) };
    // Un fil à part : si Windows ne répond pas, on continue sans lui.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _com = Com::start();
        let mut i = Info { event: BEGIN, kind: DRIVER, number: 0, text: [0; 256] };
        let mut text = [0u16; 256];
        for (a, b) in text.iter_mut().zip("Plein Régime".encode_utf16()) {
            *a = b;
        }
        i.text = text;
        let mut st = Status { code: 0, number: 0 };
        let ok = unsafe { set(&i, &mut st) } != 0;
        if ok {
            i.event = END;
            i.number = st.number;
            unsafe { set(&i, &mut st) };
        }
        let _ = tx.send(ok);
    });
    rx.recv_timeout(Duration::from_secs(120)).unwrap_or(false)
}

// ───────────────────────── Sécurité ─────────────────────────

fn security() -> Check {
    let title = mot("Sécurité", "Security");
    let health = |who: i32| {
        let f = win::system("wscapi.dll", c"WscGetSecurityProviderHealth")?;
        let ask: unsafe extern "system" fn(u32, *mut i32) -> i32 = unsafe { std::mem::transmute(f) };
        let mut h = WSC_SECURITY_PROVIDER_HEALTH_NOTMONITORED;
        // « Non surveillé » n'est pas une panne : Windows ne sait pas.
        (unsafe { ask(who as u32, &mut h) } == 0 && h != WSC_SECURITY_PROVIDER_HEALTH_NOTMONITORED).then_some(h == WSC_SECURITY_PROVIDER_HEALTH_GOOD)
    };
    let open = "windowsdefender://";
    let bad = |t| Check::new(title, Level::Bad, t).open(see(), open, "");
    match (health(WSC_SECURITY_PROVIDER_ANTIVIRUS), health(WSC_SECURITY_PROVIDER_FIREWALL)) {
        (Some(false), Some(false)) => bad(mot("Antivirus et pare-feu à vérifier.", "Check your antivirus and firewall.")),
        (Some(false), _) => bad(mot("Antivirus coupé ou pas à jour.", "Antivirus off or out of date.")),
        (_, Some(false)) => bad(mot("Pare-feu coupé.", "Firewall off.")),
        (Some(true), Some(true)) => Check::new(title, Level::Good, mot("Antivirus et pare-feu actifs.", "Antivirus and firewall on.")),
        _ => Check::silent(title).open(see(), open, ""),
    }
}

// ───────────────────────── Pilotes ─────────────────────────

/// Ce que le bouton « Revenir en arrière » ouvre : l'appli elle-même, pas une page de Windows.
pub const UNDO: &str = "pilotes";

fn devices(faulty: Option<Vec<String>>, newer: &[String], tried: bool) -> Check {
    let title = mot("Pilotes", "Drivers");
    let Some(l) = faulty else { return Check::silent(title) };
    let text = match &l[..] {
        [] => {
            return match newer {
                [] => settled(title),
                [a] => Check::new(title, Level::Hint, dire!("{a} : nouvelle version.", "{a}: new version.")),
                l => Check::new(title, Level::Hint, dire!("{} pilotes ont une nouvelle version.", "{} drivers have a new version.", l.len())),
            }
        }
        [a] if tried => dire!("« {a} » introuvable : va sur le site de sa marque.", "“{a}” not found: go to its maker's website."),
        [a] => dire!("« {a} » ne marche pas.", "“{a}” does not work."),
        [a, l @ ..] => dire!("« {a} » et {} de plus ne marchent pas.", "“{a}” and {} more do not work.", l.len()),
    };
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let c = Check::new(title, Level::Bad, text);
    if tried { c.open(see(), format!("{windows}\\System32\\mmc.exe"), "devmgmt.msc") } else { c }
}

/// Rien à installer. Des pilotes changés il y a peu se remettent d'un clic.
fn settled(title: &'static str) -> Check {
    let b = drivers::Book::load();
    let Some(day) = b.swaps.iter().map(|s| s.when).max() else { return graphics(title) };
    let n = b.swaps.len();
    let when = dire!("{:02}/{:02}", "{1:02}/{0:02}", day[2], day[1]);
    let text = if n == 1 { dire!("Un pilote changé le {when}.", "One driver changed on {when}.") } else { dire!("{n} pilotes changés, le {when}.", "{n} drivers changed, on {when}.") };
    Check::new(title, Level::Good, text).open(mot("Revenir en arrière", "Go back"), UNDO, "")
}

/// Date du pilote de la carte graphique la plus puissante, et son fabricant. Seulement les
/// cartes branchées : Windows garde aussi la trace des anciennes.
fn graphics_driver() -> Option<(String, [u32; 3])> {
    let k = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags("SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}", KEY_READ).ok()?;
    let here = win::adapters();
    let all = k.enum_keys().flatten().filter_map(|n| {
        let c = k.open_subkey_with_flags(&n, KEY_READ).ok()?;
        let (who, date): (String, String) = (c.get_value("ProviderName").ok()?, c.get_value("DriverDate").ok()?);
        let desc: String = c.get_value("DriverDesc").ok()?;
        here.contains(&desc).then_some(())?;
        Some((who, drivers::day(&date)?))
    });
    // Un portable a deux cartes : celle qui fait tourner les jeux d'abord.
    let rank = |w: &str| ["nvidia", "advanced micro", "amd", "intel"].iter().position(|m| w.to_lowercase().contains(m)).unwrap_or(9);
    all.filter(|(w, _)| rank(w) < 9).min_by_key(|(w, _)| rank(w))
}

/// Tous les appareils marchent : reste l'âge du pilote de la carte graphique.
fn graphics(title: &'static str) -> Check {
    let fine = Check::new(title, Level::Good, mot("Tous les appareils marchent.", "All devices work."));
    let Some((who, [y, m, _])) = graphics_driver() else { return fine };
    let now = win::now();
    if (now.y as u32 * 12 + now.mo as u32).saturating_sub(y * 12 + m) < 12 {
        return fine;
    }
    let w = who.to_lowercase();
    let site = if w.contains("nvidia") {
        "https://www.nvidia.com/Download/index.aspx"
    } else if w.contains("intel") {
        "https://www.intel.com/support/graphics"
    } else {
        "https://www.amd.com/support"
    };
    // Une vieille carte n'a plus de nouveau pilote : un conseil, pas une alerte.
    Check::new(title, Level::Hint, dire!("Carte graphique : pilote de {}.", "Graphics card: driver from {}.", month(m, y))).open(mot("Site officiel", "Official site"), site, "")
}

fn month(m: u32, y: u32) -> String {
    let fr = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    let en = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    format!("{} {y}", if anglais() { en } else { fr }[(m as usize - 1).min(11)])
}

// ───────────────────────── Disque et redémarrage ─────────────────────────

/// En dessous, les fichiers temporaires ne valent pas un nettoyage.
const WORTH: u64 = 1 << 30;
/// Un fichier temporaire plus récent peut encore servir.
const OLD: Duration = Duration::from_secs(7 * 86_400);

/// État du disque de Windows, et la place que rendraient les fichiers temporaires.
fn disk() -> (Check, u64) {
    let title = mot("Disque", "Drive");
    let temp = temp_dir().map_or(0, |t| sweep(&t, SystemTime::now(), false));
    let temp = if temp < WORTH { 0 } else { temp };
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let Some((free, total)) = win::disk_free(&format!("{sys}\\")) else { return (Check::silent(title), temp) };
    let drive = wear::worst_drive();
    let c = if drive.is_some_and(|d| d.failing) {
        Check::new(title, Level::Bad, mot("Un disque risque la panne : copie tes fichiers ailleurs.", "A drive may fail: copy your files somewhere else."))
    } else if let Some(d) = drive.and_then(|d| d.life).filter(|l| *l <= 10) {
        Check::new(title, Level::Hint, dire!("SSD en fin de vie ({d} %) : pense à le remplacer.", "SSD near the end of its life ({d}%): plan to replace it."))
    } else if temp > 0 {
        Check::new(title, Level::Bad, dire!("{} de fichiers temporaires à supprimer.", "{} of temporary files to delete.", gb(temp)))
    } else if free < 20 << 30 {
        Check::new(title, Level::Bad, dire!("Plus que {} libres sur {}.", "Only {} free of {}.", gb(free), gb(total))).open(see(), "ms-settings:storagesense", "")
    } else {
        let life = drive.and_then(|d| d.life).map_or(String::new(), |l| dire!(", santé {l} %", ", health {l}%"));
        Check::new(title, Level::Good, dire!("{} libres sur {}{life}.", "{} free of {}{life}.", gb(free), gb(total)))
    };
    (c, temp)
}

/// Dossier des fichiers temporaires du compte. Rien si Windows l'a rangé ailleurs que
/// d'habitude : on ne supprime pas dans un dossier qu'on ne reconnaît pas.
fn temp_dir() -> Option<PathBuf> {
    let t = PathBuf::from(std::env::var("LOCALAPPDATA").ok()?).join("Temp");
    let real = std::fs::canonicalize(&t).ok()?;
    let mine = std::fs::canonicalize(std::env::var("TEMP").ok()?).ok()?;
    // Le dossier de cette session, parfois un sous-dossier, est bien dans celui-là.
    (mine.starts_with(&real) && real.file_name().is_some_and(|n| n.eq_ignore_ascii_case("temp"))).then_some(t)
}

/// Place prise par les fichiers temporaires vieux de plus d'une semaine, supprimés si `clear`.
/// Ceux qui servent encore refusent de partir, et restent.
fn sweep(dir: &Path, now: SystemTime, clear: bool) -> u64 {
    let limit = Duration::from_secs(if clear { 120 } else { 3 });
    let start = Instant::now();
    let (mut todo, mut dirs, mut sum) = (vec![dir.to_path_buf()], vec![], 0);
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if start.elapsed() > limit {
                return sum;
            }
            // Sans suivre les liens : ils mènent à de vrais dossiers.
            let Ok(m) = e.metadata() else { continue };
            if m.is_symlink() {
                continue;
            }
            if m.is_dir() {
                dirs.push(e.path());
                todo.push(e.path());
                continue;
            }
            let old = |t: std::io::Result<SystemTime>| t.is_ok_and(|t| now.duration_since(t).is_ok_and(|a| a > OLD));
            if old(m.modified()) && old(m.created()) && (!clear || std::fs::remove_file(e.path()).is_ok()) {
                sum += m.len();
            }
        }
    }
    if clear {
        // Du plus profond au plus haut. Un dossier qui contient encore quelque chose refuse. Un
        // dossier récent reste, même vide : un programme peut compter dessus.
        for d in dirs.iter().rev() {
            if d.metadata().and_then(|m| m.created()).is_ok_and(|t| now.duration_since(t).is_ok_and(|a| a > OLD)) {
                let _ = std::fs::remove_dir(d);
            }
        }
    }
    sum
}

fn restart() -> Check {
    let title = mot("Redémarrage", "Restart");
    match win::uptime().as_secs() / 86_400 {
        0 => Check::new(title, Level::Good, mot("Fait il y a moins d'un jour.", "Done less than a day ago.")),
        1 => Check::new(title, Level::Good, mot("Fait hier.", "Done yesterday.")),
        d @ 2..=6 => Check::new(title, Level::Good, dire!("Fait il y a {d} jours.", "Done {d} days ago.")),
        d => Check::new(title, Level::Hint, dire!("Pas fait depuis {d} jours : quand tu peux.", "Not done for {d} days: when you can.")),
    }
}

fn battery(left: u8) -> Check {
    let title = mot("Batterie", "Battery");
    if left < 60 {
        Check::new(title, Level::Hint, dire!("Usée : {left} % de sa capacité d'origine.", "Worn: {left}% of its original capacity."))
    } else {
        Check::new(title, Level::Good, dire!("{left} % de sa capacité d'origine.", "{left}% of its original capacity."))
    }
}

fn applis(l: Option<&[Upgrade]>, tried: bool) -> Check {
    let title = mot("Applis", "Apps");
    match l {
        None => Check::silent(title),
        Some([]) => Check::new(title, Level::Good, mot("Tes applis sont à jour.", "Your apps are up to date.")),
        // Celles-là ont refusé : les reproposer tournerait en rond.
        Some(l) if tried => Check::new(title, Level::Hint, dire!("{} à mettre à jour depuis l'appli elle-même.", "{} to update from the app itself.", l.len())),
        Some([a]) => Check::new(title, Level::Bad, dire!("{} a une nouvelle version.", "{} has a new version.", a.name)),
        Some(l) => Check::new(title, Level::Bad, dire!("{} applis ont une nouvelle version.", "{} apps have a new version.", l.len())),
    }
}

// ───────────────────────── Objets de Windows, appelés par leur nom ─────────────────────────

const METHOD: u16 = 1;
const GET: u16 = 2;
const PUT: u16 = 4;
const IDISPATCH: GUID = GUID::from_u128(0x00020400_0000_0000_c000_000000000046);

/// VARIANT de Windows, réduit aux quatre sortes utiles.
#[repr(C)]
struct Value {
    kind: u16,
    rest: [u16; 3],
    data: u64,
    more: u64,
}

impl Value {
    const EMPTY: Value = Value { kind: 0, rest: [0; 3], data: 0, more: 0 };
    fn int32(v: i32) -> Value {
        Value { kind: 3, data: v as u32 as u64, ..Value::EMPTY }
    }
    fn bool(v: bool) -> Value {
        Value { kind: 11, data: if v { 0xFFFF } else { 0 }, ..Value::EMPTY }
    }
    fn text(s: &str) -> Value {
        Value { kind: 8, data: unsafe { SysAllocString(wide(s).as_ptr()) } as u64, ..Value::EMPTY }
    }
    /// Une date de Windows : des jours depuis le 30 décembre 1899.
    fn day(&self) -> Option<drivers::Day> {
        (self.kind == 7).then(|| drivers::from_1899(f64::from_bits(self.data))).flatten()
    }
    fn flag(&self) -> Option<bool> {
        (self.kind == 11).then_some(self.data as u16 != 0)
    }
    fn int(&self) -> Option<i32> {
        (self.kind == 3).then_some(self.data as u32 as i32)
    }
    fn string(&self) -> Option<String> {
        (self.kind == 8 && self.data != 0).then(|| unsafe {
            let p = self.data as *const u16;
            String::from_utf16_lossy(std::slice::from_raw_parts(p, SysStringLen(p) as usize))
        })
    }
}

impl Drop for Value {
    fn drop(&mut self) {
        match self.kind {
            8 => unsafe { SysFreeString(self.data as *const u16) },
            9 | 13 if self.data != 0 => drop(Object(self.data as *mut c_void)),
            _ => {}
        }
    }
}

#[repr(C)]
struct Args {
    values: *const Value,
    named: *const i32,
    count: u32,
    named_count: u32,
}

#[repr(C)]
struct Table {
    query: usize,
    add: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    type_count: usize,
    type_info: usize,
    ids: unsafe extern "system" fn(*mut c_void, *const GUID, *const *const u16, u32, u32, *mut i32) -> i32,
    invoke: unsafe extern "system" fn(*mut c_void, i32, *const GUID, u32, u16, *const Args, *mut Value, *mut c_void, *mut u32) -> i32,
}

struct Object(*mut c_void);

impl Object {
    fn create(name: &str) -> Option<Object> {
        let mut id = unsafe { zeroed::<GUID>() };
        (unsafe { CLSIDFromProgID(wide(name).as_ptr(), &mut id) } >= 0).then(|| Object::of(&id))?
    }

    fn of(id: &GUID) -> Option<Object> {
        unsafe {
            let mut o = null_mut();
            (CoCreateInstance(id, null_mut(), CLSCTX_ALL, &IDISPATCH, &mut o) >= 0 && !o.is_null()).then_some(Object(o))
        }
    }

    fn table(&self) -> &Table {
        unsafe { &**(self.0 as *const *const Table) }
    }

    fn invoke(&self, name: &str, how: u16, args: &[Value]) -> Option<Value> {
        let none: GUID = unsafe { zeroed() };
        let n = wide(name);
        let mut id = 0;
        if unsafe { (self.table().ids)(self.0, &none, &n.as_ptr(), 1, 0, &mut id) } < 0 {
            return None;
        }
        // Une affectation nomme sa valeur ainsi.
        let assign = -3;
        let named = (how == PUT) as u32;
        let a = Args { values: args.as_ptr(), named: if named > 0 { &assign } else { null() }, count: args.len() as u32, named_count: named };
        let mut out = Value::EMPTY;
        let r = unsafe { (self.table().invoke)(self.0, id, &none, 0, how, &a, &mut out, null_mut(), null_mut()) };
        (r >= 0).then_some(out)
    }

    fn call(&self, name: &str, how: u16, args: &[Value]) -> Option<Value> {
        self.invoke(name, how, args)
    }

    fn get(&self, name: &str) -> Option<Value> {
        self.invoke(name, GET, &[])
    }

    /// Le même objet, à donner à un autre : il en garde sa propre part.
    fn value(&self) -> Value {
        unsafe { (self.table().add)(self.0) };
        Value { kind: 9, data: self.0 as u64, ..Value::EMPTY }
    }

    fn put(&self, name: &str, v: Value) -> bool {
        self.invoke(name, PUT, &[v]).is_some()
    }

    fn object(&self, name: &str, how: u16, args: &[Value]) -> Option<Object> {
        let v = self.invoke(name, how, args)?;
        if v.kind != 9 || v.data == 0 {
            return None;
        }
        let o = Object(v.data as *mut c_void);
        // L'objet change de main : la valeur ne doit pas le rendre une deuxième fois.
        std::mem::forget(v);
        Some(o)
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        unsafe { (self.table().release)(self.0) };
    }
}

/// Le ménage ne prend que les vieux fichiers, et laisse les dossiers où mènent des liens.
pub fn sweep_check() -> bool {
    let d = std::env::temp_dir().join("plein-regime-essai");
    let _ = std::fs::remove_dir_all(&d);
    let ok = (|| {
        std::fs::create_dir_all(d.join("a\\b")).ok()?;
        std::fs::write(d.join("a\\b\\vieux.tmp"), [0u8; 1000]).ok()?;
        let now = SystemTime::now();
        let later = now + OLD + Duration::from_secs(60);
        // Aujourd'hui, rien n'est assez vieux. Dans une semaine, tout l'est.
        let young = sweep(&d, now, true) == 0 && d.join("a\\b\\vieux.tmp").exists();
        let seen = sweep(&d, later, false) == 1000 && d.join("a\\b\\vieux.tmp").exists();
        let gone = sweep(&d, later, true) == 1000 && !d.join("a").exists() && d.exists();
        Some(young && seen && gone)
    })();
    let _ = std::fs::remove_dir_all(&d);
    ok == Some(true)
}

pub fn self_check() -> bool {
    size_of::<Value>() == 24
        && drivers::self_check()
        && wear::self_check()
        && store::self_check()
}

/// Appelle par leur nom des objets que Windows a toujours : texte, objet, nombre et retour.
pub fn call_check() -> bool {
    let com = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) } >= 0;
    let ok = (|| {
        let f = Object::create("Scripting.FileSystemObject")?;
        let base = f.call("GetBaseName", METHOD, &[Value::text("C:\\a\\rapport.txt")])?.string()?;
        let d = Object::create("Scripting.Dictionary")?;
        d.call("Add", METHOD, &[Value::text("deux"), Value::text("un")])?;
        d.put("CompareMode", Value::int32(0));
        let n = d.get("Count")?.int()?;
        let folder = f.object("GetFolder", METHOD, &[Value::text("C:\\")])?.call("Path", GET, &[])?.string()?;
        // Les arguments se rangent du dernier au premier : « un » est la clé.
        let two = d.call("Item", GET, &[Value::text("un")])?.string()?;
        Some(base == "rapport" && n == 1 && folder.starts_with("C:") && two == "deux")
    })();
    if com {
        unsafe { CoUninitialize() };
    }
    ok == Some(true)
}

/// Tout ce que l'appli lit pour l'état du PC, en détail. Pour l'essai sur un vrai Windows.
pub fn trial() -> Vec<String> {
    let mut l = vec![format!("disque {:?}, batterie {:?}, pires {:?}", wear::worst_drive(), wear::battery(), wear::self_check())];
    let t = Instant::now();
    let r = look(false);
    l.push(format!("vu en {:.1} s, à faire : {:?}", t.elapsed().as_secs_f32(), r.todo));
    l.extend(r.checks.iter().map(|c| format!("{} [{:?}] {}", c.title, c.level, c.text)));
    l.push(format!("pilote graphique {:?}, cartes {:?}", graphics_driver(), win::adapters()));
    let _com = Com::start();
    l.push(format!("redémarrage attendu : {}", reboot_wanted()));
    let all = drivers::present().unwrap_or_default();
    l.push(format!("{} appareils, {} avec une date, {:?}", all.len(), all.iter().filter(|d| d.dated()).count(), Pulse::take()));
    let Some(session) = Object::create("Microsoft.Update.Session") else {
        l.push("pas de session de mise à jour".into());
        return l;
    };
    for (online, what) in [(false, SOFTWARE), (true, SOFTWARE), (true, DRIVERS)] {
        let t = Instant::now();
        match search(&session, online, what) {
            None => l.push(format!("recherche en ligne={online} refusée, {:.1} s", t.elapsed().as_secs_f32())),
            Some(u) => {
                l.push(format!("recherche en ligne={online} : {} trouvées, {:.1} s", u.len(), t.elapsed().as_secs_f32()));
                for u in &u {
                    let eula = u.get("EulaAccepted").and_then(|v| v.flag());
                    let asks = u.object("InstallationBehavior", GET, &[]).and_then(|b| b.get("CanRequestUserInput")?.flag());
                    let o = offer(u);
                    let to = drivers::target(&o, &all).map(|d| d.name.clone());
                    l.push(format!("  {} | voulue {} | contrat {eula:?} | question {asks:?} | {o:?} pour {to:?}", name(u), wanted(u)));
                }
            }
        }
    }
    l
}

/// Installe pour de vrai la plus petite mise à jour proposée : la base de l'antivirus, sinon la
/// première. Seulement pour l'essai sur une machine jetable.
pub fn trial_install() -> String {
    let _com = Com::start();
    let Some(session) = Object::create("Microsoft.Update.Session") else { return "pas de session".into() };
    let Some(l) = search(&session, true, SOFTWARE) else { return "recherche refusée".into() };
    let small = |u: &&Object| name(u).contains("KB2267602") || name(u).contains("KB890830");
    let Some(u) = l.iter().find(small).or(l.first()) else { return "rien à installer".into() };
    format!("{} : {:?}", name(u), install(&session, u))
}
