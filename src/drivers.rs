//! Pilotes : lesquels mettre à jour, vérifier après, et revenir en arrière.
//!
//! Le pilote lui-même vient de Windows Update (voir `health`). Ici, on choisit ceux qui valent
//! le coup sans risquer un écran noir ou un PC qui ne démarre plus, on compare le PC avant et
//! après, et on remet l'ancien si quelque chose ne marche plus.

use std::collections::BTreeSet;
use std::mem::{size_of, size_of_val, zeroed};
use std::ptr::{null, null_mut};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Foundation::{HWND, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Media::Audio::waveOutGetNumDevs;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

use crate::config::{data_dir, load_json, log, save_json};
use crate::langue::mot;
use crate::win::{self, wide};

/// Année, mois, jour : se compare dans l'ordre.
pub type Day = [u32; 3];

#[derive(Clone, Debug, Default)]
pub struct Device {
    /// Son adresse dans Windows.
    id: String,
    pub name: String,
    class: String,
    /// Ce que son pilote doit savoir reconnaître, en minuscules.
    matches: Vec<String>,
    /// Zéro : il marche.
    problem: u32,
    date: Option<Day>,
    /// Fiche du pilote en place, « oem12.inf ».
    inf: String,
}

/// Coupé par l'utilisateur, débranché, ou en attente d'un redémarrage : ce n'est pas une panne.
fn serious(problem: u32) -> bool {
    problem != 0 && ![CM_PROB_DISABLED, CM_PROB_HARDWARE_DISABLED, CM_PROB_PHANTOM, CM_PROB_NEED_RESTART, CM_PROB_HELD_FOR_EJECT].contains(&problem)
}

impl Device {
    pub fn broken(&self) -> bool {
        serious(self.problem)
    }
    pub fn dated(&self) -> bool {
        self.date.is_some()
    }
}

/// Appareils branchés. Rien : Windows n'a pas répondu.
pub fn present() -> Option<Vec<Device>> {
    unsafe {
        let set = SetupDiGetClassDevsW(null(), null(), null_mut(), DIGCF_ALLCLASSES | DIGCF_PRESENT);
        if set == INVALID_HANDLE_VALUE as isize {
            return None;
        }
        let classes = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags("SYSTEM\\CurrentControlSet\\Control\\Class", KEY_READ).ok();
        let mut out = vec![];
        for i in 0.. {
            let mut d: SP_DEVINFO_DATA = zeroed();
            d.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
            if SetupDiEnumDeviceInfo(set, i, &mut d) == 0 {
                break;
            }
            // Une ou plusieurs lignes de texte, séparées par des zéros.
            let read = |what| {
                let mut b = [0u16; 2048];
                let mut n = 0;
                let ok = SetupDiGetDeviceRegistryPropertyW(set, &d, what, null_mut(), b.as_mut_ptr() as *mut u8, size_of_val(&b) as u32, &mut n) != 0;
                let s = if ok { String::from_utf16_lossy(&b[..(n as usize / 2).min(b.len())]) } else { String::new() };
                s.split('\0').map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect::<Vec<_>>()
            };
            let one = |what| read(what).into_iter().next();
            let (mut status, mut problem) = (0, 0);
            if CM_Get_DevNode_Status(&mut status, &mut problem, d.DevInst, 0) != CR_SUCCESS || status & DN_HAS_PROBLEM == 0 {
                problem = 0;
            }
            let key = one(SPDRP_DRIVER).and_then(|k| classes.as_ref()?.open_subkey_with_flags(k, KEY_READ).ok());
            let value = |n: &str| key.as_ref().and_then(|k| k.get_value::<String, _>(n).ok()).unwrap_or_default();
            out.push(Device {
                id: instance(set, &d),
                name: one(SPDRP_FRIENDLYNAME).or_else(|| one(SPDRP_DEVICEDESC)).unwrap_or_else(|| mot("Appareil inconnu", "Unknown device").into()),
                class: one(SPDRP_CLASS).unwrap_or_default(),
                matches: read(SPDRP_HARDWAREID).into_iter().chain(read(SPDRP_COMPATIBLEIDS)).map(|s| s.to_lowercase()).collect(),
                problem,
                date: day(&value("DriverDate")),
                inf: value("InfPath"),
            });
        }
        SetupDiDestroyDeviceInfoList(set);
        Some(out)
    }
}

unsafe fn instance(set: HDEVINFO, d: &SP_DEVINFO_DATA) -> String {
    let mut b = [0u16; 260];
    if SetupDiGetDeviceInstanceIdW(set, d, b.as_mut_ptr(), b.len() as u32, null_mut()) == 0 {
        return String::new();
    }
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])
}

/// « 11-20-2026 » : mois, jour, année.
pub fn day(s: &str) -> Option<Day> {
    let l: Vec<u32> = s.split(['-', '/']).filter_map(|x| x.trim().parse().ok()).collect();
    let [m, d, y] = l[..] else { return None };
    ((1..=12).contains(&m) && (1..=31).contains(&d) && y > 2000).then_some([y, m, d])
}

// ───────────────────────── Choisir ─────────────────────────

/// Familles où un nouveau pilote s'installe même si l'ancien marche. Ni écran, ni disque, ni
/// carte mère, ni clavier ou souris : une panne y empêcherait de revenir en arrière.
const FAMILIES: &[&str] = &["net", "media", "bluetooth", "camera", "image", "printer", "biometric", "monitor", "ports", "wpd", "sensor", "smartcardreader", "mtd"];

/// Un pilote proposé par Windows Update.
#[derive(Clone, Debug, Default)]
pub struct Offer {
    /// Famille, selon Microsoft.
    pub class: String,
    /// L'appareil qu'il fait marcher.
    pub hardware: String,
    pub date: Option<Day>,
}

/// L'appareil qui a besoin de ce pilote, s'il y en a un. Un micrologiciel n'est jamais pris :
/// une coupure de courant au mauvais moment peut bloquer le PC pour de bon.
pub fn target<'a>(o: &Offer, all: &'a [Device]) -> Option<&'a Device> {
    if o.class.eq_ignore_ascii_case("firmware") || o.hardware.to_lowercase().starts_with("uefi") {
        return None;
    }
    let id = o.hardware.to_lowercase();
    let mine: Vec<&Device> = all.iter().filter(|d| !d.class.eq_ignore_ascii_case("firmware") && d.matches.contains(&id)).collect();
    if let Some(d) = mine.iter().find(|d| d.broken()) {
        return Some(d);
    }
    // Windows Update propose parfois plus vieux que ce qui est en place.
    let newer = |d: &Device| matches!((o.date, d.date), (Some(new), Some(old)) if new > old);
    mine.into_iter().find(|d| FAMILIES.iter().any(|f| d.class.eq_ignore_ascii_case(f)) && newer(d))
}

// ───────────────────────── Comparer avant et après ─────────────────────────

/// Ce qui marche sur le PC, en ce moment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pulse {
    broken: BTreeSet<String>,
    internet: bool,
    sound: bool,
    screens: usize,
}

impl Pulse {
    pub fn take() -> Pulse {
        Pulse {
            broken: present().unwrap_or_default().into_iter().filter(Device::broken).map(|d| d.id).collect(),
            internet: crate::health::internet(),
            sound: unsafe { waveOutGetNumDevs() } > 0,
            screens: win::screen_count() as usize,
        }
    }

    /// Ce qui marchait et ne marche plus.
    fn lost(&self, now: &Pulse) -> Option<&'static str> {
        if now.broken.difference(&self.broken).next().is_some() {
            Some(mot("un appareil ne marchait plus", "a device stopped working"))
        } else if self.internet && !now.internet {
            Some(mot("Internet ne marchait plus", "the Internet stopped working"))
        } else if self.sound && !now.sound {
            Some(mot("le son ne marchait plus", "the sound stopped working"))
        } else if now.screens < self.screens {
            Some(mot("un écran s'était éteint", "a screen went off"))
        } else {
            None
        }
    }

    /// Laisse aux appareils le temps de redémarrer, puis dit ce qui manque encore. Le Wi-Fi met
    /// parfois une demi-minute à revenir.
    pub fn check(&self) -> Option<&'static str> {
        let mut calm = 0;
        let mut lost = None;
        for _ in 0..20 {
            std::thread::sleep(Duration::from_secs(3));
            lost = self.lost(&Pulse::take());
            calm = if lost.is_none() { calm + 1 } else { 0 };
            if calm == 2 {
                return None;
            }
        }
        lost
    }
}

// ───────────────────────── Revenir en arrière ─────────────────────────

/// Un pilote remplacé, et de quoi remettre l'ancien.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Swap {
    id: String,
    pub name: String,
    old: String,
    pub when: Day,
    /// Pas encore vérifié : il attend un redémarrage.
    pending: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub swaps: Vec<Swap>,
    /// Le PC avant le premier pilote en attente.
    before: Pulse,
    /// Heure du démarrage de Windows à ce moment-là, en secondes.
    boot: u64,
}

const BOOK: &str = "pilotes.json";
/// Au-delà, un problème ne vient plus de là.
const KEEP_DAYS: u64 = 30;

fn boot() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    now.as_secs().saturating_sub(win::uptime().as_secs())
}

fn today() -> Day {
    let n = win::now();
    [n.y as u32, n.mo as u32, n.d as u32]
}

/// Des jours depuis le 30 décembre 1899, la façon de Windows d'écrire une date.
pub fn from_1899(days: f64) -> Option<Day> {
    // Du 30/12/1899 au 01/03/0000, origine commode pour retrouver l'année et le mois.
    let z = (days as i64).checked_add(693_899)?;
    if !(730_000..800_000).contains(&z) {
        return None;
    }
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    Some([(yoe + era * 400 + (m <= 2) as i64) as u32, m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32])
}

/// Nombre de jours depuis une origine fixe : de quoi mesurer un écart.
fn count(d: Day) -> u64 {
    let (y, m) = if d[1] <= 2 { (d[0] as u64 - 1, d[1] as u64 + 12) } else { (d[0] as u64, d[1] as u64) };
    365 * y + y / 4 - y / 100 + y / 400 + (153 * (m - 3) + 2) / 5 + d[2] as u64
}

impl Book {
    /// Pilotes remplacés depuis moins d'un mois.
    pub fn load() -> Book {
        let mut b: Book = load_json(BOOK).unwrap_or_default();
        let now = count(today());
        b.swaps.retain(|s| s.when[0] > 2000 && now.saturating_sub(count(s.when)) <= KEEP_DAYS);
        b
    }

    fn save(&self) {
        if self.swaps.is_empty() {
            let _ = std::fs::remove_file(data_dir().join(BOOK));
        } else {
            save_json(BOOK, self);
        }
    }

    /// Note un pilote AVANT de le remplacer.
    pub fn add(&mut self, d: &Device, before: &Pulse) {
        if !self.swaps.iter().any(|s| s.pending) {
            self.before = before.clone();
            self.boot = boot();
        }
        self.swaps.retain(|s| s.id != d.id);
        self.swaps.push(Swap { id: d.id.clone(), name: d.name.clone(), old: d.inf.clone(), when: today(), pending: true });
        self.save();
    }

    /// Le dernier noté marche : plus rien à vérifier.
    pub fn trust(&mut self) {
        if let Some(s) = self.swaps.last_mut() {
            s.pending = false;
        }
        self.save();
    }

    /// Le dernier noté n'a pas été installé : rien à remettre.
    pub fn forget_last(&mut self) {
        self.swaps.pop();
        self.save();
    }

    /// Remet l'ancien pilote du dernier noté.
    pub fn undo_last(&mut self) -> bool {
        let ok = self.swaps.pop().is_none_or(|s| back(&s));
        self.save();
        ok
    }

    /// Remet tous les anciens pilotes. Rend ceux que Windows a refusés.
    pub fn undo_all(&mut self) -> Vec<String> {
        let failed: Vec<String> = std::mem::take(&mut self.swaps).iter().rev().filter(|s| !back(s)).map(|s| s.name.clone()).collect();
        self.save();
        failed
    }
}

/// Des pilotes attendaient un redémarrage, et il a eu lieu.
pub fn waiting() -> bool {
    let b = Book::load();
    b.swaps.iter().any(|s| s.pending) && boot().abs_diff(b.boot) >= 120
}

/// Après un redémarrage : les pilotes qui l'attendaient marchent-ils ? Sinon, les anciens
/// reviennent. Rend ce qu'il faut dire.
pub fn after_restart() -> Option<String> {
    if !waiting() {
        return None;
    }
    let mut b = Book::load();
    let lost = b.before.check();
    let names = b.swaps.iter().filter(|s| s.pending).map(|s| s.name.clone()).collect::<Vec<_>>().join(", ");
    let Some(why) = lost else {
        b.swaps.iter_mut().for_each(|s| s.pending = false);
        b.save();
        log(&format!("pilotes vérifiés après le redémarrage : {names}"));
        return None;
    };
    let (bad, good): (Vec<_>, Vec<_>) = std::mem::take(&mut b.swaps).into_iter().partition(|s| s.pending);
    let ok = bad.iter().rev().fold(true, |ok, s| back(s) && ok);
    b.swaps = good;
    b.save();
    log(&format!("pilotes remis après le redémarrage : {names}, {why}, {}", if ok { "accepté" } else { "refusé" }));
    Some(if ok {
        dire!("Après le redémarrage, {why}. Anciens pilotes remis : {names}.", "After the restart, {why}. Previous drivers are back: {names}.")
    } else {
        dire!("Après le redémarrage, {why}. Windows a refusé de remettre : {names}. Utilise le point de restauration.", "After the restart, {why}. Windows refused to put back: {names}. Use the restore point.")
    })
}

/// « Restaurer le pilote » de Windows. S'il n'a pas gardé l'ancien à part, on le réinstalle
/// depuis sa réserve.
fn back(s: &Swap) -> bool {
    let rolled = roll(&s.id);
    let ok = rolled || again(&s.old);
    log(&format!("pilote de {} : {}", s.name, if rolled { "ancien remis" } else if ok { "ancien réinstallé" } else { "ancien refusé par Windows" }));
    ok
}

fn roll(id: &str) -> bool {
    type Roll = unsafe extern "system" fn(HDEVINFO, *const SP_DEVINFO_DATA, HWND, u32, *mut i32) -> i32;
    let Some(f) = win::system("newdev.dll", c"DiRollbackDriver") else { return false };
    unsafe {
        let roll: Roll = std::mem::transmute(f);
        let set = SetupDiCreateDeviceInfoList(null(), null_mut());
        if set == INVALID_HANDLE_VALUE as isize {
            return false;
        }
        let mut d: SP_DEVINFO_DATA = zeroed();
        d.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        let mut reboot = 0;
        let ok = SetupDiOpenDeviceInfoW(set, wide(id).as_ptr(), null_mut(), 0, &mut d) != 0 && roll(set, &d, null_mut(), ROLLBACK_FLAG_NO_UI, &mut reboot) != 0;
        SetupDiDestroyDeviceInfoList(set);
        ok
    }
}

fn again(inf: &str) -> bool {
    type Install = unsafe extern "system" fn(HWND, *const u16, u32, *mut i32) -> i32;
    // Seulement une fiche de la réserve de Windows, jamais un chemin.
    if !inf.to_lowercase().ends_with(".inf") || inf.contains(['\\', '/', ':']) {
        return false;
    }
    let Some(f) = win::system("newdev.dll", c"DiInstallDriverW") else { return false };
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let mut reboot = 0;
    unsafe {
        let install: Install = std::mem::transmute(f);
        install(null_mut(), wide(&format!("{root}\\INF\\{inf}")).as_ptr(), DIIRFLAG_FORCE_INF, &mut reboot) != 0
    }
}

pub fn self_check() -> bool {
    let dev = |id: &str, class: &str, problem, date| Device { id: id.into(), class: class.into(), matches: vec![format!("pci\\{id}")], problem, date, ..Default::default() };
    let all = [
        dev("wifi", "Net", 0, Some([2024, 5, 1])),
        dev("ecran", "Display", 0, Some([2020, 1, 1])),
        dev("disque", "SCSIAdapter", 0, Some([2020, 1, 1])),
        dev("puce", "System", 28, None),
        dev("coupe", "Net", CM_PROB_DISABLED, Some([2025, 1, 1])),
    ];
    let offer = |h: &str, date| Offer { hardware: format!("PCI\\{h}"), date, ..Default::default() };
    let found = |o: &Offer| target(o, &all).map(|d| d.id.clone());
    let new = Some([2026, 3, 1]);
    let choice = found(&offer("WIFI", new)).as_deref() == Some("wifi")
        && found(&offer("wifi", Some([2023, 1, 1]))).is_none()
        && found(&offer("wifi", None)).is_none()
        && found(&offer("ecran", new)).is_none()
        && found(&offer("disque", new)).is_none()
        && found(&offer("puce", None)).as_deref() == Some("puce")
        && found(&Offer { class: "Firmware".into(), ..offer("puce", new) }).is_none()
        && found(&offer("absent", new)).is_none();
    let p = |b: &[&str], internet, sound, screens| Pulse { broken: b.iter().map(|s| s.to_string()).collect(), internet, sound, screens };
    let was = p(&["vieux"], true, true, 2);
    let pulse = was.lost(&was).is_none()
        && was.lost(&p(&[], true, true, 2)).is_none()
        && was.lost(&p(&["vieux", "neuf"], true, true, 2)).is_some()
        && was.lost(&p(&["vieux"], false, true, 2)).is_some()
        && was.lost(&p(&["vieux"], true, false, 2)).is_some()
        && was.lost(&p(&["vieux"], true, true, 1)).is_some()
        && p(&[], false, false, 1).lost(&p(&[], false, false, 1)).is_none();
    // 1er janvier 2000 : 36526. 29 février 2024 : 45351.
    let dates = from_1899(46_385.0) == Some([2026, 12, 29]) && from_1899(45_351.0) == Some([2024, 2, 29]) && from_1899(36_526.4) == Some([2000, 1, 1]) && from_1899(0.0).is_none();
    choice && pulse && dates && count([2027, 1, 2]) - count([2026, 12, 29]) == 4 && count([2024, 3, 1]) - count([2024, 2, 28]) == 2 && day("20-11-2026").is_none() && !again("C:\\ailleurs.inf")
}

/// Pour l'essai sur un vrai Windows : l'appareil qui répond à ce nom, et son pilote.
pub fn trial(hardware: &str) -> Option<(String, Option<Day>, String, u32)> {
    present()?.into_iter().find(|d| d.matches.contains(&hardware.to_lowercase())).map(|d| (d.id, d.date, d.inf, d.problem))
}

/// Pour le même essai : seulement par la réserve de Windows.
pub fn trial_again(old: &str) -> bool {
    again(old)
}

/// Pour le même essai : remet l'ancien pilote, par les deux chemins l'un après l'autre.
pub fn trial_back(hardware: &str, old: &str) -> (bool, bool) {
    let Some(t) = trial(hardware) else { return (false, false) };
    (roll(&t.0), again(old))
}
