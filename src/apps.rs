//! Applis d'arrière-plan. Liste fermée, volontairement : Plein Régime ne ferme
//! ni ne ralentit jamais un programme qui n'y figure pas ou que tu n'as pas
//! ajouté toi-même.

use crate::config::{CustomApp, Profile};
use crate::win::{self, Usage};

#[derive(Clone, Debug)]
pub struct App {
    pub key: String,
    pub label: String,
    /// Programmes de l'appli. Le premier est celui à relancer.
    pub names: Vec<String>,
    /// Fermée par le réglage Maximum, sauf choix contraire.
    pub close_by_default: bool,
    /// La ralentir gênerait (appel vocal, musique).
    pub never_slow: bool,
    /// Navigateur : souvent actif sans fenêtre. On ne propose de le rouvrir que s'il en avait une.
    pub browser: bool,
    /// Vit près de l'horloge, même quand une de ses fenêtres est ouverte : fond d'écran animé,
    /// synchronisation de fichiers.
    pub background: bool,
    /// Pour la rouvrir sans fenêtre.
    pub quiet: &'static str,
    /// Pour le rouvrir comme il était, s'il avait une fenêtre.
    pub back: &'static str,
    /// Option prévue par l'appli pour se quitter proprement elle-même.
    pub leave: &'static str,
    /// Une partie de l'appli est un service de Windows : on l'arrête comme tel, et il
    /// repart après la partie.
    pub service: bool,
    pub custom: bool,
}

impl App {
    pub fn owns(&self, name: &str) -> bool {
        self.names.iter().any(|n| n.eq_ignore_ascii_case(name))
    }
}

const BROWSERS: &[(&str, &str, &str)] = &[
    ("brave", "Brave", "brave.exe"),
    ("chrome", "Chrome", "chrome.exe"),
    ("edge", "Edge", "msedge.exe"),
    ("firefox", "Firefox", "firefox.exe"),
    ("opera", "Opera", "opera.exe"),
    ("vivaldi", "Vivaldi", "vivaldi.exe"),
    // Le navigateur, pas l'antivirus du même nom : lui n'est jamais touché.
    ("avast", "Avast Browser", "AvastBrowser.exe"),
];

/// clé, nom, programmes, option de relance discrète
const OTHERS: &[(&str, &str, &[&str], &str)] = &[
    ("discord", "Discord", &["Discord.exe"], "--start-minimized"),
    ("steam", "Steam", &["steam.exe", "steamwebhelper.exe"], "-silent"),
    // Sans « EpicWebHelper.exe » : beaucoup de jeux Unreal, dont Valorant, lancent le leur pour
    // leurs pages web. Celui d'Epic s'arrête avec lui.
    ("epic", "Epic Games", &["EpicGamesLauncher.exe"], "-silent"),
    ("ea", "EA app", &["EADesktop.exe"], ""),
    ("ubisoft", "Ubisoft Connect", &["upc.exe", "UbisoftConnect.exe"], ""),
    ("battlenet", "Battle.net", &["Battle.net.exe"], "--autostarted"),
    ("gog", "GOG Galaxy", &["GalaxyClient.exe"], "/launchViaAutoStart"),
    ("overwolf", "Overwolf", &["Overwolf.exe", "OverwolfBrowser.exe", "OverwolfHelper.exe", "OverwolfHelper64.exe"], ""),
    ("curseforge", "CurseForge", &["CurseForge.exe"], ""),
    ("spotify", "Spotify", &["Spotify.exe"], "--autostart --minimized"),
    ("onedrive", "OneDrive", &["OneDrive.exe"], "/background"),
    ("gdrive", "Google Drive", &["GoogleDriveFS.exe"], "--startup_mode"),
    ("dropbox", "Dropbox", &["Dropbox.exe"], "/systemstartup"),
    ("teams", "Teams", &["ms-teams.exe", "Teams.exe"], ""),
    ("whatsapp", "WhatsApp", &["WhatsApp.exe", "WhatsApp.Root.exe"], ""),
    ("telegram", "Telegram", &["Telegram.exe"], "-startintray"),
    ("phone", "Mobile connecté", &["PhoneExperienceHost.exe"], ""),
    ("wallpaper", "Wallpaper Engine", &["wallpaper64.exe", "wallpaper32.exe", "wallpaperui.exe"], ""),
    ("lively", "Lively Wallpaper", &["Lively.exe", "livelywpf.exe"], ""),
    ("ollama", "Ollama", &["ollama app.exe", "ollama.exe"], ""),
    ("claude", "Claude", &["claude.exe"], ""),
    // Le dernier est un service : il tourne sans fenêtre, et garde plusieurs centaines de Mo.
    ("ccleaner", "CCleaner", &["CCleaner64.exe", "CCleaner.exe", "CCleaner_service.exe"], "/MONITOR"),
    // Garde ses captures en mémoire : jusqu'à 250 Mo sans fenêtre ouverte.
    ("capture", "Outil Capture", &["SnippingTool.exe"], ""),
    ("widgets", "Widgets Windows", &["Widgets.exe"], ""),
    ("adobe", "Adobe Creative Cloud", &["Creative Cloud.exe"], ""),
];

pub fn catalog(custom: &[CustomApp]) -> Vec<App> {
    let base = App {
        key: String::new(),
        label: String::new(),
        names: vec![],
        close_by_default: true,
        never_slow: false,
        browser: false,
        background: false,
        quiet: "",
        back: "",
        leave: "",
        service: false,
        custom: false,
    };
    let b = BROWSERS.iter().map(|(k, l, n)| App {
        key: k.to_string(),
        label: l.to_string(),
        names: vec![n.to_string()],
        browser: true,
        // Les onglets reviennent avec lui. Firefox n'a pas cette option.
        back: if *k == "firefox" { "" } else { "--restore-last-session" },
        ..base.clone()
    });
    let o = OTHERS.iter().map(|(k, l, n, q)| App {
        key: k.to_string(),
        label: l.to_string(),
        names: n.iter().map(|s| s.to_string()).collect(),
        // La musique, et ce qui travaille peut-être encore : à l'utilisateur de le dire.
        close_by_default: !matches!(*k, "spotify" | "claude"),
        never_slow: matches!(*k, "spotify" | "discord"),
        background: matches!(*k, "wallpaper" | "lively" | "onedrive" | "gdrive" | "dropbox"),
        quiet: q,
        leave: match *k {
            "steam" => "-shutdown",
            "onedrive" => "/shutdown",
            _ => "",
        },
        service: *k == "ccleaner",
        ..base.clone()
    });
    let c = custom.iter().map(|c| App {
        key: format!("perso:{}", c.exe.to_lowercase()),
        label: c.label.clone(),
        names: vec![c.exe.clone()],
        custom: true,
        ..base.clone()
    });
    b.chain(o).chain(c).collect()
}

/// Déjà dans la liste d'origine.
pub fn known(exe: &str) -> bool {
    OTHERS.iter().flat_map(|o| o.2).chain(BROWSERS.iter().map(|b| &b.2)).any(|n| n.eq_ignore_ascii_case(exe))
}

pub fn closes(p: &Profile, a: &App) -> bool {
    a.close_by_default != p.flipped_apps.contains(&a.key)
}

/// Programmes sans fenêtre à eux, qui gardent de la mémoire pendant une partie : pages
/// web cachées de Steam, menu Démarrer, recherche, widgets, barre Xbox… On ne les ferme
/// pas : on dit seulement à Windows que le jeu passe avant eux. Ceux que le jeu a lancés
/// lui-même font partie de lui (`win::family`) : on n'y touche pas.
pub const HELPERS: &[&str] = &[
    "steamwebhelper.exe", "EpicGamesLauncher.exe", "msedgewebview2.exe", "SearchHost.exe",
    "StartMenuExperienceHost.exe", "ShellExperienceHost.exe", "PhoneExperienceHost.exe", "CrossDeviceService.exe",
    "CrossDeviceResume.exe", "Widgets.exe", "WidgetService.exe", "WidgetBoard.exe", "GameBar.exe", "GameBarFTServer.exe",
    "XboxPcAppFT.exe", "XboxPcTray.exe", "SystemSettings.exe", "Copilot.exe", "M365Copilot.exe", "olk.exe",
    "Microsoft.SharePoint.exe", "OfficeClickToRun.exe", "backgroundTaskHost.exe", "RuntimeBroker.exe", "CompPkgSrv.exe",
];

/// Programmes dont dépend Windows, un jeu, un anticheat ou cette appli : jamais proposés.
const FORBIDDEN: &[&str] = &[
    "epicwebhelper", "unrealcefsubprocess", "explorer", "dwm", "applicationframehost", "systemsettings", "textinputhost", "shellexperiencehost",
    "startmenuexperiencehost", "searchhost", "searchapp", "lockapp", "taskmgr", "csrss", "winlogon", "services", "lsass",
    "svchost", "pleinregime", "vgtray", "vgc", "easyanticheat", "beservice", "nvcontainer", "nvidia", "radeonsoftware",
    "conhost", "sihost", "ctfmon", "securityhealth", "mmc", "consent", "claude", "powershell", "windowsterminal", "cmd",
];

pub fn can_add(exe: &str) -> bool {
    let e = exe.to_lowercase();
    e.ends_with(".exe") && !FORBIDDEN.iter().any(|f| e.starts_with(f))
}

/// Programmes ouverts que l'utilisateur peut ajouter : (exe, nom lisible).
pub fn addable(known: &[App], games: &[String]) -> Vec<(String, String)> {
    win::windowed_programs()
        .into_iter()
        .filter(|(exe, _)| can_add(exe) && !known.iter().any(|a| a.owns(exe)))
        .filter(|(exe, _)| !games.iter().any(|g| g.eq_ignore_ascii_case(exe)))
        .map(|(exe, title)| {
            let stem = exe[..exe.len() - 4].to_string();
            // « Document - Appli » : le nom de l'appli est en général à la fin.
            let last = title.rsplit(" - ").next().unwrap_or("").trim().to_string();
            let ok = !last.is_empty() && last.chars().count() <= 24;
            (exe, if ok { last } else { stem })
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct Running {
    pub key: String,
    pub label: String,
    pub memory: u64,
    pub pids: Vec<u32>,
}

/// Claude fait travailler une petite machine virtuelle, comptée à part par Windows. Elle
/// s'arrête avec lui. Celle de Linux (WSL) porte un autre nom.
const CLAUDE_VM: &str = "vmmem";

/// Applis de la liste ouvertes en ce moment, les plus gourmandes d'abord.
pub fn running(list: &[App], usage: &[Usage]) -> Vec<Running> {
    let mut v: Vec<Running> = list
        .iter()
        .filter_map(|a| {
            let mine: Vec<&Usage> = usage.iter().filter(|u| a.owns(&u.name)).collect();
            (!mine.is_empty()).then(|| Running {
                key: a.key.clone(),
                label: a.label.clone(),
                memory: mine.iter().map(|u| u.mem).sum::<u64>() + usage.iter().filter(|u| a.key == "claude" && u.name.eq_ignore_ascii_case(CLAUDE_VM)).map(|u| u.mem).sum::<u64>(),
                pids: mine.iter().map(|u| u.pid).collect(),
            })
        })
        .collect();
    v.sort_by_key(|r| std::cmp::Reverse(r.memory));
    v
}
