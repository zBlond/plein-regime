//! Windows allégé : couper ce qui tourne pour rien, et pouvoir tout remettre.
//!
//! Même règle que pour le boost : l'ancienne valeur est notée dans `allege.json`
//! AVANT chaque changement. Rien n'est désinstallé. L'antivirus, le pare-feu et
//! les mises à jour ne sont jamais touchés.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use winreg::enums::*;
use winreg::{RegKey, RegValue};

use crate::config::{load_json, log, save_json};
use crate::langue::{fixe, mot};
use crate::win;

// ───────────────────────── Retour en arrière ─────────────────────────

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Undo {
    Value {
        /// Réglage de tout le PC, et pas seulement du compte.
        machine: bool,
        path: String,
        name: String,
        /// Type et octets d'origine. Vide : la valeur n'existait pas.
        old: Option<(u32, Vec<u8>)>,
        /// Clé créée par nous : supprimée au retour si elle est vide.
        made: bool,
    },
    Service {
        name: String,
        start: u32,
        running: bool,
    },
}

/// Changements en cours, rangés par élément.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    done: BTreeMap<String, Vec<Undo>>,
}

const BOOK: &str = "allege.json";

impl Book {
    fn load() -> Book {
        let mut b: Book = load_json(BOOK).unwrap_or_default();
        // Un réglage protégé noté mais jamais accepté : rien à remettre, donc rien à écrire.
        let held = |u: &Undo, f: &Feature| matches!(u, Undo::Value { machine, path, name, .. } if f.cuts.iter().any(|c| c.name == name && hive(*machine).open_subkey(path).is_ok_and(|k| k.get_value::<u32, _>(name).is_ok_and(|v| v == c.value))));
        for f in FEATURES.iter().filter(|f| !f.page.is_empty()) {
            if b.done.get(f.key).is_some_and(|l| !l.iter().any(|u| held(u, f))) {
                b.done.remove(f.key);
            }
        }
        b
    }
    fn save(&self) -> bool {
        save_json(BOOK, self)
    }
}

fn hive(machine: bool) -> RegKey {
    RegKey::predef(if machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER })
}

/// Note l'ancienne valeur, puis écrit la nouvelle. Ne touche à rien si elle n'a
/// pas pu être notée.
fn write(b: &mut Book, key: &str, machine: bool, path: &str, name: &str, value: RegValue) -> bool {
    let known = b.done.get(key).is_some_and(|l| l.iter().any(|u| matches!(u, Undo::Value { path: p, name: n, .. } if p == path && n == name)));
    if !known {
        let k = hive(machine).open_subkey(path).ok();
        let old = k.as_ref().and_then(|k| k.get_raw_value(name).ok()).map(|v| (v.vtype as u32, v.bytes.to_vec()));
        let u = Undo::Value { machine, path: path.into(), name: name.into(), old, made: k.is_none() };
        b.done.entry(key.into()).or_default().push(u);
        if !b.save() {
            return false;
        }
    }
    let ok = hive(machine).create_subkey(path).is_ok_and(|(k, _)| k.set_raw_value(name, &value).is_ok());
    if !ok && !known {
        // Refusé : il n'y a rien à remettre.
        if let Some(l) = b.done.get_mut(key) {
            l.pop();
            if l.is_empty() {
                b.done.remove(key);
            }
        }
        b.save();
    }
    ok
}

fn undo(u: &Undo) -> bool {
    match u {
        Undo::Value { machine, path, name, old, made } => {
            let Ok(k) = hive(*machine).open_subkey_with_flags(path, KEY_READ | KEY_WRITE) else {
                return old.is_none(); // la clé a disparu : rien à remettre
            };
            let ok = match old.as_ref().and_then(|(t, b)| Some(RegValue { vtype: reg_type(*t)?, bytes: b.clone() })) {
                Some(v) => k.set_raw_value(name, &v).is_ok(),
                None => k.delete_value(name).is_ok() || k.get_raw_value(name).is_err(),
            };
            if *made && k.enum_values().next().is_none() && k.enum_keys().next().is_none() {
                let _ = hive(*machine).delete_subkey(path);
            }
            ok
        }
        Undo::Service { name, start, running } => {
            let ok = win::set_service_start_type(name, *start);
            if *running {
                win::start_service(name);
            }
            ok
        }
    }
}

/// Défait un élément. Vrai si tout est revenu.
fn give_back(b: &mut Book, key: &str) -> bool {
    let Some(l) = b.done.get(key).cloned() else { return true };
    let left: Vec<Undo> = l.into_iter().rev().filter(|u| !undo(u)).collect();
    let ok = left.is_empty();
    if ok {
        b.done.remove(key);
    } else {
        b.done.insert(key.into(), left.into_iter().rev().collect());
    }
    b.save();
    ok
}

fn reg_type(t: u32) -> Option<RegType> {
    [REG_NONE, REG_SZ, REG_EXPAND_SZ, REG_BINARY, REG_DWORD, REG_MULTI_SZ, REG_QWORD].into_iter().find(|x| x.clone() as u32 == t)
}

fn dword(v: u32) -> RegValue {
    RegValue { vtype: REG_DWORD, bytes: v.to_le_bytes().to_vec() }
}

// ───────────────────────── Fonctions de Windows ─────────────────────────

struct Cut {
    machine: bool,
    path: &'static str,
    name: &'static str,
    /// Valeur qui coupe la fonction.
    value: u32,
    /// Valeur normale, si elle doit être écrite. Vide : l'absence suffit.
    normal: Option<u32>,
}

pub struct Feature {
    key: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    /// Dit à la place de `detail` une fois la fonction coupée, si ça change quelque chose de visible.
    pub after: &'static str,
    cuts: &'static [Cut],
    service: &'static str,
    programs: &'static [&'static str],
    /// Début du nom des entrées de démarrage qui vont avec.
    linked: &'static str,
    /// Interrupteur de Windows que son propriétaire peut avoir coupé lui-même : zéro, coupé.
    own: Option<(&'static str, &'static str)>,
    /// Page des paramètres où le couper à la main, quand Windows refuse qu'une appli le fasse.
    pub page: &'static str,
}

const ADVANCED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";

const CONTENT: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager";

const fn policy(machine: bool, path: &'static str, name: &'static str, value: u32) -> Cut {
    Cut { machine, path, name, value, normal: None }
}
const fn content(name: &'static str) -> Cut {
    Cut { machine: false, path: CONTENT, name, value: 0, normal: Some(1) }
}

pub const FEATURES: &[Feature] = &[
    Feature {
        key: "widgets",
        title: "Widgets",
        detail: "Météo et actualités de la barre des tâches",
        after: "",
        cuts: &[policy(true, "SOFTWARE\\Policies\\Microsoft\\Dsh", "AllowNewsAndInterests", 0)],
        service: "",
        programs: &["Widgets.exe", "WidgetService.exe", "WidgetBoard.exe"],
        linked: "",
        own: Some((ADVANCED, "TaskbarDa")),
        page: "ms-settings:taskbar",
    },
    Feature {
        key: "copilot",
        title: "Copilot au démarrage",
        detail: "L'assistant de Microsoft s'ouvre tout seul",
        after: "",
        cuts: &[policy(false, "Software\\Policies\\Microsoft\\Windows\\WindowsCopilot", "TurnOffWindowsCopilot", 1)],
        service: "",
        programs: &["Copilot.exe", "mscopilot.exe"],
        linked: "Microsoft.Copilot_",
        own: None,
        page: "",
    },
    Feature {
        key: "edge",
        title: "Edge en arrière-plan",
        detail: "Préchargé même si tu ne l'ouvres jamais",
        after: "Coupé : Edge se dira « géré par une organisation », c'est normal",
        cuts: &[
            policy(true, "SOFTWARE\\Policies\\Microsoft\\Edge", "StartupBoostEnabled", 0),
            policy(true, "SOFTWARE\\Policies\\Microsoft\\Edge", "BackgroundModeEnabled", 0),
        ],
        service: "",
        programs: &["msedge.exe"],
        linked: "MicrosoftEdgeAutoLaunch_",
        own: None,
        page: "",
    },
    Feature {
        key: "recherche",
        title: "Recherche web du menu Démarrer",
        detail: "Chaque mot tapé est aussi cherché sur Internet",
        after: "Coupée : le menu ne cherche plus que sur ton PC",
        cuts: &[policy(false, "Software\\Policies\\Microsoft\\Windows\\Explorer", "DisableSearchBoxSuggestions", 1)],
        service: "",
        programs: &["SearchHost.exe"],
        linked: "",
        own: None,
        page: "",
    },
    Feature {
        key: "pubs",
        title: "Pubs et applis suggérées",
        detail: "Windows en installe parfois sans demander",
        after: "",
        cuts: &[
            content("SilentInstalledAppsEnabled"),
            content("PreInstalledAppsEnabled"),
            content("OemPreInstalledAppsEnabled"),
            content("SystemPaneSuggestionsEnabled"),
            content("SoftLandingEnabled"),
            content("SubscribedContent-338388Enabled"),
            content("SubscribedContent-338389Enabled"),
            content("SubscribedContent-353694Enabled"),
            content("SubscribedContent-353696Enabled"),
        ],
        service: "",
        programs: &[],
        linked: "",
        own: None,
        page: "",
    },
    Feature {
        key: "telemetrie",
        title: "Envoi de statistiques à Microsoft",
        detail: "Envoyées en fond, sans lien avec les mises à jour",
        after: "",
        cuts: &[],
        service: "DiagTrack",
        programs: &[],
        linked: "",
        own: None,
        page: "",
    },
];

const DISABLED: u32 = 4;

impl Feature {
    /// L'état réel, lu dans Windows : quelqu'un d'autre a pu le changer.
    fn on(&self) -> bool {
        let value = |c: &Cut| hive(c.machine).open_subkey(c.path).ok()?.get_value::<u32, _>(c.name).ok();
        let by_hand = self.own.is_some_and(|(path, name)| hive(false).open_subkey(path).is_ok_and(|k| k.get_value::<u32, _>(name).is_ok_and(|v| v == 0)));
        let cut = by_hand || self.cuts.iter().all(|c| value(c) == Some(c.value));
        let service = self.service.is_empty() || win::service_start_type(self.service).is_none_or(|t| t == DISABLED);
        !(cut && service)
    }

    /// Coupe ou rétablit. Vrai si Windows a accepté.
    pub fn set(&self, on: bool) -> bool {
        let mut b = Book::load();
        // Un réglage que Windows protège : on n'essaie pas d'y écrire. Un antivirus peut
        // prendre cet essai pour une attaque. Seul ce que l'appli y a déjà mis est repris.
        if !self.page.is_empty() && !(on && b.done.contains_key(self.key)) {
            log(&format!("windows allégé : {}, à changer dans la page de Windows", self.title));
            return false;
        }
        let ok = if on { self.restore(&mut b) } else { self.cut(&mut b) };
        log(&format!("windows allégé : {} {}{}", self.title, if on { "remis" } else { "coupé" }, if ok { "" } else { ", refusé en partie" }));
        ok
    }

    fn cut(&self, b: &mut Book) -> bool {
        let mut ok = true;
        for c in self.cuts {
            ok &= write(b, self.key, c.machine, c.path, c.name, dword(c.value));
        }
        for s in startup_all().iter().filter(|s| self.owns(s)) {
            s.apply(b, self.key, false);
        }
        if let (false, Some(start)) = (self.service.is_empty(), win::service_start_type(self.service)) {
            if start != DISABLED {
                let running = win::service_running(self.service);
                b.done.entry(self.key.into()).or_default().push(Undo::Service { name: self.service.into(), start, running });
                ok &= b.save() && win::set_service_start_type(self.service, DISABLED);
                if running {
                    win::stop_service(self.service);
                }
            }
        }
        ok
    }

    fn restore(&self, b: &mut Book) -> bool {
        let ok = give_back(b, self.key);
        // Coupé par quelqu'un d'autre : on revient au réglage normal de Windows.
        for c in self.cuts {
            let Ok(k) = hive(c.machine).open_subkey_with_flags(c.path, KEY_READ | KEY_WRITE) else { continue };
            if k.get_value::<u32, _>(c.name).is_ok_and(|v| v == c.value) {
                let _ = match c.normal {
                    Some(n) => k.set_value(c.name, &n),
                    None => k.delete_value(c.name),
                };
            }
        }
        if !self.service.is_empty() && win::service_start_type(self.service) == Some(DISABLED) {
            win::set_service_start_type(self.service, 2);
            win::start_service(self.service);
        }
        ok && self.on()
    }

    fn owns(&self, s: &Startup) -> bool {
        !self.linked.is_empty() && s.name.starts_with(self.linked)
    }
}

// ───────────────────────── Applis au démarrage ─────────────────────────

#[derive(Clone, Debug, PartialEq)]
enum Place {
    /// Même interrupteur que le gestionnaire des tâches.
    Approved { machine: bool, path: String },
    /// Appli du Microsoft Store.
    Store { path: String },
}

/// Ce qu'on perdrait en coupant une appli au démarrage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stays {
    #[default]
    No,
    Files,
    Device,
    Safety,
    Updates,
}

impl Stays {
    pub fn why(self) -> &'static str {
        match self {
            Stays::No => "",
            Stays::Files => mot("Sauvegarde tes fichiers", "Backs up your files"),
            Stays::Device => mot("Fait marcher un appareil branché", "Runs a connected device"),
            Stays::Safety => mot("Protège ta connexion", "Protects your connection"),
            Stays::Updates => mot("Garde un programme à jour", "Keeps a program up to date"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Startup {
    /// Nom technique, celui de Windows.
    name: String,
    pub label: String,
    /// Programme lancé, pour connaître sa mémoire. Vide si inconnu.
    exe: String,
    pub on: bool,
    /// Pourquoi « Tout couper » la laisse. Vide : elle est coupée, elle s'ouvre très bien à la
    /// demande.
    pub stays: Stays,
    pub memory: u64,
    place: Place,
}

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN32: &str = "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved";
const STORE: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\SystemAppData";

/// Début du nom technique ou du programme, nom lisible.
const KNOWN: &[(&str, &str)] = &[
    ("discord", "Discord"),
    ("steam", "Steam"),
    ("epicgameslauncher", "Epic Games"),
    ("eadesktop", "EA app"),
    ("ealauncher", "EA app"),
    ("ubisoft", "Ubisoft Connect"),
    ("battle.net", "Battle.net"),
    ("gogalaxy", "GOG Galaxy"),
    ("galaxyclient", "GOG Galaxy"),
    ("riotclient", "Riot Client"),
    ("roblox", "Roblox"),
    ("plariumplay", "Plarium Play"),
    ("overwolf", "Overwolf"),
    ("curseforge", "CurseForge"),
    ("spotify", "Spotify"),
    ("com.squirrel.teams", "Teams"),
    ("msteams", "Teams"),
    ("teams", "Teams"),
    ("skype", "Skype"),
    ("googlechromeautolaunch", "Chrome préchargé"),
    ("avastbrowserautolaunch", "Avast Browser préchargé"),
    ("avgbrowserautolaunch", "AVG Browser préchargé"),
    ("bravesoftware", "Brave préchargé"),
    ("brave", "Brave préchargé"),
    ("opera", "Opera"),
    ("vivaldi", "Vivaldi"),
    ("adobe", "Adobe"),
    ("ccxprocess", "Adobe"),
    ("microsoft.549981c3f5f10", "Cortana"),
    ("microsoft.yourphone", "Mobile connecté"),
    ("microsoft.gamingapp", "Xbox"),
    ("microsoft.powerautomatedesktop", "Power Automate"),
    ("microsoft.windowsterminal", "Terminal"),
    ("microsoft.todos", "To Do"),
    ("microsoft.outlookforwindows", "Outlook"),
    ("microsoft.startexperiencesapp", "Actualités de Windows"),
    ("envoyer à onenote", "OneNote"),
    ("send to onenote", "OneNote"),
    ("5319275a.whatsappdesktop", "WhatsApp"),
    ("whatsapp", "WhatsApp"),
    ("telegram", "Telegram"),
    ("wallpaperengine", "Wallpaper Engine"),
    ("wallpaper64", "Wallpaper Engine"),
    ("ollama", "Ollama"),
    ("claude", "Claude"),
    ("onedrive", "OneDrive"),
    ("googledrivefs", "Google Drive"),
    ("dropbox", "Dropbox"),
    ("icloud", "iCloud"),
    ("lghub", "Logitech G HUB"),
    ("logioptions", "Logitech Options"),
    ("icue", "Corsair iCUE"),
    ("steelseries", "SteelSeries GG"),
    ("sunjavaupdatesched", "Java"),
    ("jusched", "Java"),
];

/// Celles que « Tout couper » laisse, avec la raison affichée. Un bout du nom suffit.
const LEFT_ON: &[(Stays, &[&str])] = &[
    (Stays::Files, &["onedrive", "googledrivefs", "dropbox", "icloud", "megasync", "pcloud", "nextcloud", "owncloud", "protondrive", "backblaze", "bztray", "acronis", "macrium", "veeam", "carbonite", "synology", "kdrive", "hubic"]),
    (
        Stays::Device,
        &[
            "lghub", "logioptions", "logi options", "logitech", "icue", "corsair", "steelseries", "hyperx", "roccat", "glorious", "wootility", "redragon", "elgato", "streamdeck", "stream deck", "wacom", "xp-pen", "pentablet",
            "huion", "voicemeeter", "focusrite", "soundblaster", "sound blaster", "displaylink", "epson", "canon", "brother", "brstmon", "eptnk", "hpprint", "scansnap",
        ],
    ),
    (Stays::Safety, &["vpn", "wireguard", "cloudflare warp"]),
    (Stays::Updates, &["sunjavaupdatesched", "jusched"]),
];

/// Sécurité, son, pavé tactile, touches et outils du constructeur, aide à la lecture : jamais
/// proposés. Un antivirus coupé au démarrage laisserait le PC sans protection.
const KEEP: &[&str] = &[
    "securityhealth", "vanguard", "vgtray", "rtkaud", "rthdv", "realtek", "waves", "nahimic", "dolby", "dts", "synaptics",
    "syntp", "etdctrl", "elan", "touchpad", "hotkey", "nvbackend", "nvidia", "radeon", "amdrs", "igfx", "intel", "asus",
    "armoury", "lenovo", "omen", "hpseu", "nitro", "predator", "acer", "msicenter", "msi center", "dragoncenter", "dell", "alienware", "gigabyte",
    "razer", "plein regime", "pleinregime", "windowsdefender", "bitlocker", "microsoft.sechealthui", "conexant", "cxaudio", "cirrus",
    "avastui", "avast antivirus", "avgui", "avg antivirus", "avira", "avgnt", "norton", "symantec", "mcafee", "mcui", "kaspersky", "avp.exe", "bitdefender", "bdagent", "ecmds", "egui.exe", "eset security",
    "malwarebytes", "mbam", "sophos", "f-secure", "fsecure", "trendmicro", "trend micro", "panda security", "psunmain", "comodo", "zonealarm", "webroot", "wrsa", "gdata", "g data", "bullguard", "totalav", "emsisoft",
    "nvda", "jaws", "zoomtext", "supernova",
];

/// Programme désigné par une ligne de commande. Discord et Teams passent par un
/// petit lanceur qui nomme le vrai programme ensuite.
fn program(cmd: &str) -> String {
    // Sans toucher aux accents : les positions trouvées restent valables dans l'original.
    let low = cmd.to_ascii_lowercase();
    let file = |s: &str| {
        let end = s.to_ascii_lowercase().find(".exe").map(|i| i + 4)?;
        Some(s[..end].trim_matches(['"', ' ']).rsplit(['\\', '/']).next()?.to_string())
    };
    low.find("--processstart").and_then(|i| file(&cmd[i + 14..])).or_else(|| file(cmd)).unwrap_or_default()
}

/// « SpotifyAB.SpotifyMusic_zpdnekdrzrea0 » devient « SpotifyMusic ».
fn readable(name: &str) -> String {
    let base = name.split('_').next().unwrap_or(name);
    let base = base.rsplit("electron.app.").next().unwrap_or(base).trim_end_matches(".lnk").trim_end_matches(".url");
    let last = if base.contains(' ') { base } else { base.rsplit('.').find(|s| !s.is_empty()).unwrap_or(base) };
    last.trim().to_string()
}

/// Son nom lisible, et ce qu'on perdrait en la coupant.
fn describe(name: &str, exe: &str) -> (String, Stays) {
    let (n, e) = (name.to_lowercase(), exe.to_lowercase());
    let label = KNOWN.iter().find(|k| n.starts_with(k.0) || e.starts_with(k.0)).map_or_else(|| readable(name), |k| k.1.to_string());
    let stays = LEFT_ON.iter().find(|l| l.1.iter().any(|k| n.contains(k) || e.contains(k))).map_or(Stays::No, |l| l.0);
    (label, stays)
}

fn kept(name: &str, exe: &str) -> bool {
    let (n, e) = (name.to_lowercase(), exe.to_lowercase());
    KEEP.iter().any(|k| n.contains(k) || e.contains(k))
}

fn startup_all() -> Vec<Startup> {
    let mut out: Vec<Startup> = vec![];
    let mut push = |name: String, exe: String, on: bool, place: Place| {
        let (label, stays) = describe(&name, &exe);
        out.push(Startup { name, label, exe, on, stays, memory: 0, place });
    };
    let approved = |machine: bool, path: &str, name: &str| {
        // Premier octet pair : activée. Absente : activée aussi.
        let v = hive(machine).open_subkey(path).ok().and_then(|k| k.get_raw_value(name).ok());
        v.is_none_or(|v| v.bytes.first().is_none_or(|b| b % 2 == 0))
    };
    for (machine, run, list) in [(false, RUN, "Run"), (true, RUN, "Run"), (true, RUN32, "Run32")] {
        let Ok(k) = hive(machine).open_subkey(run) else { continue };
        let path = format!("{APPROVED}\\{list}");
        for (name, _) in k.enum_values().flatten() {
            let cmd: String = k.get_value(&name).unwrap_or_default();
            if name.is_empty() || cmd.is_empty() {
                continue;
            }
            let on = approved(machine, &path, &name);
            push(name, program(&cmd), on, Place::Approved { machine, path: path.clone() });
        }
    }
    for (machine, var) in [(false, "APPDATA"), (true, "ProgramData")] {
        let dir = PathBuf::from(std::env::var(var).unwrap_or_default()).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup");
        let path = format!("{APPROVED}\\StartupFolder");
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.eq_ignore_ascii_case("desktop.ini") && e.path().is_file() {
                let on = approved(machine, &path, &name);
                let exe = if Path::new(&name).extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) { name.clone() } else { String::new() };
                push(name, exe, on, Place::Approved { machine, path: path.clone() });
            }
        }
    }
    if let Ok(k) = hive(false).open_subkey(STORE) {
        for app in k.enum_keys().flatten() {
            let Ok(a) = k.open_subkey(&app) else { continue };
            for task in a.enum_keys().flatten() {
                let Ok(state) = a.open_subkey(&task).and_then(|t| t.get_value::<u32, _>("State")) else { continue };
                // 2 et 4 : activée. 3 et 4 : fixée par une administration, on n'y touche pas.
                if state <= 2 {
                    push(app.clone(), String::new(), state == 2, Place::Store { path: format!("{STORE}\\{app}\\{task}") });
                }
            }
        }
    }
    out
}

impl Startup {
    /// « Tout couper » s'en charge-t-il ?
    pub fn cuttable(&self) -> bool {
        self.on && self.stays == Stays::No
    }

    /// Une même appli peut se lancer de deux façons : chacune a sa fiche.
    fn key(&self) -> String {
        match &self.place {
            Place::Approved { machine, path } => format!("demarrage:{machine}:{}:{}", path.rsplit('\\').next().unwrap_or(""), self.name),
            Place::Store { path } => format!("demarrage:{}", path.trim_start_matches(STORE)),
        }
    }

    fn apply(&self, b: &mut Book, key: &str, on: bool) -> bool {
        match &self.place {
            Place::Approved { machine, path } => {
                let mut v = vec![0u8; 12];
                v[0] = if on { 2 } else { 3 };
                write(b, key, *machine, path, &self.name, RegValue { vtype: REG_BINARY, bytes: v })
            }
            // 2 : activée. 1 : coupée par l'utilisateur, l'appli n'a pas le droit d'y revenir.
            Place::Store { path } => write(b, key, false, path, "State", dword(if on { 2 } else { 1 })),
        }
    }

    pub fn set(&self, on: bool) -> bool {
        let mut b = Book::load();
        let key = self.key();
        // Retour à l'état d'origine quand on le connaît, sinon écriture directe.
        let mut ok = if b.done.contains_key(&key) { give_back(&mut b, &key) } else { true };
        if startup_all().iter().find(|s| s.key() == key).is_some_and(|s| s.on != on) {
            ok = self.apply(&mut b, &key, on);
        }
        log(&format!("windows allégé : {} au démarrage {}{}", self.label, if on { "remise" } else { "coupée" }, if ok { "" } else { ", refusé" }));
        ok
    }
}

// ───────────────────────── Vue d'ensemble ─────────────────────────

#[derive(Clone, Debug, Default)]
pub struct State {
    /// Une par fonction de `FEATURES` : (active, mémoire utilisée en ce moment).
    pub features: Vec<(bool, u64)>,
    pub startup: Vec<Startup>,
    /// Entrées gardées sans les montrer : sécurité, son, constructeur.
    pub kept: usize,
    /// Changements que « Tout remettre » annulerait.
    pub changed: usize,
}

impl State {
    /// Même liste, dans l'ordre où elle était déjà affichée.
    pub fn in_order_of(mut self, before: &State) -> State {
        let place = |s: &Startup| before.startup.iter().position(|b| b.key() == s.key()).unwrap_or(usize::MAX);
        self.startup.sort_by_key(place);
        self
    }
}

pub fn read() -> State {
    let usage = win::usage();
    let memory = |names: &[&str]| usage.iter().filter(|u| names.iter().any(|n| n.eq_ignore_ascii_case(&u.name))).map(|u| u.mem).sum();
    let features = FEATURES.iter().map(|f| (f.on(), memory(f.programs))).collect();
    let book = Book::load();
    // Une appli du Store coupée n'est montrée que si c'est nous qui l'avons fait :
    // beaucoup déclarent un démarrage qu'elles n'ont jamais utilisé.
    let shown = |s: &Startup| s.on || !matches!(s.place, Place::Store { .. }) || book.done.contains_key(&s.key());
    let all: Vec<Startup> = startup_all().into_iter().filter(|s| !FEATURES.iter().any(|f| f.owns(s)) && shown(s)).collect();
    let (hidden, mut startup): (Vec<_>, Vec<_>) = all.into_iter().partition(|s| kept(&s.name, &s.exe));
    for s in &mut startup {
        s.memory = if s.exe.is_empty() { 0 } else { memory(&[&s.exe]) };
    }
    // Les actives d'abord, puis par nom.
    startup.sort_by_key(|s| (!s.on, s.label.to_lowercase()));
    State { features, startup, kept: hidden.len(), changed: book.done.len() }
}

/// Reste-t-il quelque chose que « Tout couper » peut couper ?
pub fn left() -> bool {
    let s = read();
    FEATURES.iter().zip(&s.features).any(|(f, on)| on.0 && f.page.is_empty()) || s.startup.iter().any(Startup::cuttable)
}

/// Coupe tout ce qui peut l'être sans rien perdre. Renvoie le nombre de coupés, et le nom de
/// ceux que Windows a refusés.
pub fn lighten() -> (usize, Vec<String>) {
    let s = read();
    let a = FEATURES.iter().zip(&s.features).filter(|(_, f)| f.0).map(|(f, _)| (f.set(false), fixe(f.title).to_string()));
    let b = s.startup.iter().filter(|s| s.cuttable()).map(|s| (s.set(false), fixe(&s.label).to_string()));
    let (ok, non): (Vec<_>, Vec<_>) = a.chain(b).partition(|r| r.0);
    (ok.len(), non.into_iter().map(|r| r.1).collect())
}

/// Remet tout comme avant. Renvoie le nombre d'éléments que Windows a refusés.
pub fn restore_all() -> usize {
    let mut b = Book::load();
    let keys: Vec<String> = b.done.keys().cloned().collect();
    let left = keys.iter().filter(|k| !give_back(&mut b, k)).count();
    log(&format!("windows allégé : tout remis, {left} refusé(s)"));
    left
}

pub fn self_check() -> bool {
    program("\"C:\\Users\\a\\AppData\\Local\\Discord\\Update.exe\" --processStart Discord.exe") == "Discord.exe"
        && program("C:\\Program Files\\Steam\\steam.exe -silent") == "steam.exe"
        && describe("5319275A.WhatsAppDesktop_cv1g1gvanyjgm", "") == ("WhatsApp".to_string(), Stays::No)
        && describe("GoogleChromeAutoLaunch_1234", "chrome.exe") == ("Chrome préchargé".to_string(), Stays::No)
        && describe("Medal", "Medal.exe") == ("Medal".to_string(), Stays::No)
        && describe("OneDrive", "OneDrive.exe") == ("OneDrive".to_string(), Stays::Files)
        && describe("EPLTarget\\P0000", "EPSON Status Monitor.exe").1 == Stays::Device
        && describe("SunJavaUpdateSched", "jusched.exe") == ("Java".to_string(), Stays::Updates)
        && readable("Contoso.SuperOutil_abc") == "SuperOutil"
        && readable("Mon Outil.lnk") == "Mon Outil"
        && kept("Riot Vanguard", "vgtray.exe")
        && describe("com.adobe.creativecloud", "Creative Cloud.exe").1 == Stays::No
        && kept("AvastUI.exe", "AvLaunch.exe")
        && kept("Malwarebytes Windows Notification", "mbamtray.exe")
        && !kept("AvastBrowserAutoLaunch_12", "AvastBrowser.exe")
        && !kept("Discord", "Discord.exe")
}
