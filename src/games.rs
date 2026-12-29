//! Recherche des jeux installés : Steam, Epic, Riot, Roblox, et recherche
//! par nom dans la liste des programmes Windows.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use winreg::enums::*;
use winreg::RegKey;

use crate::win;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Store {
    Steam,
    Epic,
    Other,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub store: Store,
    /// Programme ou lien à ouvrir. Vide si le jeu n'a pas été trouvé.
    pub target: String,
    pub args: String,
    /// Noms des programmes qui prouvent que le jeu tourne.
    pub processes: Vec<String>,
    /// Programmes lourds du jeu, pour l'icône et le choix de la carte graphique.
    pub main_exes: Vec<String>,
    /// Anticheat repéré : Plein Régime n'ouvre jamais le processus du jeu.
    pub protected: bool,
    pub custom: bool,
    /// Images du jeu trouvées sur le PC : bandeau et jaquette.
    #[serde(default)]
    pub hero: String,
    #[serde(default)]
    pub cover: String,
    /// Fichier qui porte le logo du jeu, celui de la barre des tâches.
    #[serde(default)]
    pub icon: String,
}

impl Game {
    pub fn found(&self) -> bool {
        !self.target.is_empty()
    }
}

/// Programmes annexes à ne pas confondre avec le jeu.
const HELPERS: &[&str] = &[
    "crash", "redist", "vcredist", "dxsetup", "dotnet", "unins", "setup", "install", "easyanticheat", "battleye",
    "beservice", "cefprocess", "cefsharp", "subprocess", "webhelper", "report", "prereq", "updater", "helper",
    "activation", "touchup", "cleanup", "anticheat", "ace-", "webview", "webengine",
];

const ANTICHEATS: &[&str] = &[
    "easyanticheat", "battleye", "beservice", "anticheat", "nprotect", "gameguard", "xigncode", "wellbia", "equ8",
    "vanguard", "ace-base",
];

struct Scan {
    exes: Vec<(PathBuf, u64)>,
    protected: bool,
}

fn anticheat(name: &str) -> bool {
    ANTICHEATS.iter().any(|a| name.contains(a))
}

/// Dossiers qui rangent plusieurs jeux ou programmes : au-dessus, ce n'est plus le jeu.
const SHELVES: &[&str] = &[
    "program files", "program files (x86)", "common", "steamapps", "epic games", "xboxgames", "riot games", "gog games",
    "ubisoft game launcher", "games", "jeux", "downloads", "téléchargements", "desktop", "bureau", "documents", "local", "roaming",
];

/// Le programme choisi est souvent au fond du jeu (`Jeu\Binaries\Win64`) et l'anticheat à sa
/// racine : on regarde aussi dans les dossiers du dessus, sans quitter le jeu.
fn anticheat_above(folder: &Path) -> bool {
    folder.ancestors().skip(1).take(4).take_while(|d| d.parent().is_some() && !SHELVES.contains(&file_name(d).to_lowercase().as_str())).any(|d| {
        std::fs::read_dir(d).is_ok_and(|l| l.flatten().take(2000).any(|e| anticheat(&e.file_name().to_string_lossy().to_lowercase())))
    })
}

/// Parcourt le dossier d'un jeu, avec une limite pour rester rapide.
fn scan(root: &Path) -> Scan {
    let mut out = Scan { exes: vec![], protected: false };
    let mut todo = vec![(root.to_path_buf(), 0)];
    let mut seen = 0;
    while let Some((dir, depth)) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 15_000 {
                return out;
            }
            let name = e.file_name().to_string_lossy().to_lowercase();
            if anticheat(&name) {
                out.protected = true;
            }
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                // Navigateur caché livré avec certains lanceurs : jamais le jeu.
                if depth < 5 && !name.contains("webview") {
                    todo.push((e.path(), depth + 1));
                }
            } else if name.ends_with(".exe") && !HELPERS.iter().any(|h| name.contains(h)) {
                out.exes.push((e.path(), e.metadata().map(|m| m.len()).unwrap_or(0)));
            }
        }
    }
    out.exes.sort_by_key(|(p, n)| {
        let ship = p.to_string_lossy().to_lowercase().contains("-shipping");
        (std::cmp::Reverse(ship), std::cmp::Reverse(*n))
    });
    out
}

const PICTURES: &[&str] = &[".jpg", ".jpeg", ".png", ".webp", ".bmp"];

/// Grande image livrée avec le jeu ou son lanceur : fond du lanceur, écran de
/// démarrage. Vide si rien ne ressemble à un décor.
fn local_art(root: &Path) -> String {
    let mut todo = vec![(root.to_path_buf(), 0)];
    let (mut seen, mut read) = (0, 0);
    let mut best: Option<(f32, PathBuf)> = None;
    while let Some((dir, depth)) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 12_000 || read > 150 {
                todo.clear();
                break;
            }
            let name = e.file_name().to_string_lossy().to_lowercase();
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                if depth < 6 && !["paks", "binaries", "engine", "logs", "locales", "crashes"].contains(&name.as_str()) {
                    todo.push((e.path(), depth + 1));
                }
                continue;
            }
            let bytes = e.metadata().map_or(0, |m| m.len());
            if !PICTURES.iter().any(|x| name.ends_with(x)) || !(40_000..24_000_000).contains(&bytes) {
                continue;
            }
            read += 1;
            let Ok((w, h)) = image::image_dimensions(e.path()) else { continue };
            let splash = name.starts_with("splash");
            let shape = (1.25..2.8).contains(&(w as f32 / h.max(1) as f32));
            if shape && (w >= 1000 || (splash && w >= 480)) {
                // Au-delà de 1920 de large, plus grand n'est pas mieux.
                let score = w.min(1920) as f32 * if splash { 1.2 } else { 1.0 };
                if best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, e.path()));
                }
            }
        }
    }
    best.map(|b| text(&b.1)).unwrap_or_default()
}

/// Dernière capture d'écran prise dans le jeu.
fn latest_picture(dirs: &[PathBuf]) -> String {
    dirs.iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|rd| rd.flatten())
        .filter(|e| PICTURES.iter().any(|x| e.file_name().to_string_lossy().to_lowercase().ends_with(x)))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| text(&e.path()))
        .unwrap_or_default()
}

fn or_else(a: String, b: impl FnOnce() -> String) -> String {
    if a.is_empty() { b() } else { a }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn text(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\")
}

/// Lettres et chiffres seulement : « The 7DS: Origin » et « the7dsorigin.exe » se ressemblent.
fn plain(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn from_folder(id: &str, name: &str, store: Store, root: &Path, target: String) -> Game {
    let s = scan(root);
    // Le programme qui porte le nom du jeu a presque toujours le bon logo.
    let wanted = plain(name);
    let named = s.exes.iter().map(|(p, _)| p).find(|p| {
        let stem = plain(&p.file_stem().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default());
        stem.len() >= 4 && (wanted == stem || wanted.starts_with(&stem) || stem.starts_with(&wanted))
    });
    let icon = named.map(|p| text(p)).unwrap_or_default();
    let mut seen = HashSet::new();
    let processes =
        s.exes.iter().map(|(p, _)| file_name(p)).filter(|n| seen.insert(n.to_lowercase())).take(40).collect();
    Game {
        id: id.into(),
        name: name.into(),
        store,
        target,
        args: String::new(),
        processes,
        main_exes: s.exes.iter().take(2).map(|(p, _)| text(p)).collect(),
        protected: s.protected,
        custom: false,
        hero: String::new(),
        cover: String::new(),
        icon,
    }
}

// ───────────────────────── Steam ─────────────────────────

/// Logo officiel d'un jeu Steam : celui du raccourci et de la liste de la bibliothèque.
fn steam_icon(id: &str) -> Option<String> {
    let places = ["SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall", "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"];
    places.iter().find_map(|p| {
        let k = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(format!("{p}\\Steam App {id}")).ok()?;
        let f = k.get_value::<String, _>("DisplayIcon").ok()?;
        let f = f.trim_matches('"').to_string();
        Path::new(&f).is_file().then_some(f)
    })
}

fn steam_root() -> Option<PathBuf> {
    let user = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Valve\\Steam")
        .and_then(|k| k.get_value::<String, _>("SteamPath"));
    let machine = || {
        RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey("SOFTWARE\\WOW6432Node\\Valve\\Steam")
            .and_then(|k| k.get_value::<String, _>("InstallPath"))
    };
    user.or_else(|_| machine()).ok().map(PathBuf::from).filter(|p| p.is_dir())
}

/// Valeurs d'une clé dans un fichier Valve : `"cle"  "valeur"`.
pub fn vdf_values(content: &str, key: &str) -> Vec<String> {
    content
        .lines()
        .filter_map(|l| {
            let mut parts = l.trim().split('"').skip(1).step_by(2);
            let k = parts.next()?;
            let v = parts.next()?;
            k.eq_ignore_ascii_case(key).then(|| v.replace("\\\\", "\\"))
        })
        .collect()
}

/// Steam range ses images dans `librarycache`, à plat ou dans un dossier par jeu
/// selon sa version.
fn steam_art(root: &Path, id: &str, name: &str) -> String {
    let base = root.join("appcache\\librarycache");
    let direct = [base.join(format!("{id}_{name}")), base.join(id).join(name)];
    let found = direct.into_iter().find(|p| p.is_file()).or_else(|| {
        std::fs::read_dir(base.join(id)).ok()?.flatten().map(|e| e.path().join(name)).find(|p| p.is_file())
    });
    found.map(|p| text(&p)).unwrap_or_default()
}

fn steam_games(root: &Path) -> Vec<Game> {
    let mut libs = vec![root.to_path_buf()];
    if let Ok(c) = std::fs::read_to_string(root.join("steamapps\\libraryfolders.vdf")) {
        libs.extend(vdf_values(&c, "path").into_iter().map(PathBuf::from));
    }
    let mut seen = HashSet::new();
    let mut out = vec![];
    for lib in libs {
        let Ok(rd) = std::fs::read_dir(lib.join("steamapps")) else { continue };
        for e in rd.flatten() {
            let f = e.file_name().to_string_lossy().into_owned();
            if !(f.starts_with("appmanifest_") && f.ends_with(".acf")) {
                continue;
            }
            let Ok(c) = std::fs::read_to_string(e.path()) else { continue };
            let one = |k| vdf_values(&c, k).into_iter().next();
            let (Some(id), Some(name), Some(dir)) = (one("appid"), one("name"), one("installdir")) else { continue };
            let low = name.to_lowercase();
            let tool = ["steamworks", "proton", "steam linux", "steamvr", "wallpaper engine", "soundpad"]
                .iter()
                .any(|t| low.contains(t));
            if tool || !seen.insert(id.clone()) {
                continue;
            }
            let folder = lib.join("steamapps\\common").join(dir);
            let mut g =
                from_folder(&format!("steam:{id}"), &name, Store::Steam, &folder, format!("steam://rungameid/{id}"));
            // Counter-Strike 2 : anticheat intégré, sans fichier repérable.
            g.protected |= id == "730";
            g.hero = steam_art(root, &id, "library_hero.jpg");
            // Steam a changé de nom de fichier en cours de route.
            g.cover = or_else(steam_art(root, &id, "library_600x900.jpg"), || steam_art(root, &id, "library_capsule.jpg"));
            if let Some(i) = steam_icon(&id) {
                g.icon = i;
            }
            if !g.processes.is_empty() {
                out.push(g);
            }
        }
    }
    out
}

// ───────────────────────── Epic ─────────────────────────

fn epic_games() -> Vec<Game> {
    let base = std::env::var("PROGRAMDATA").unwrap_or_else(|_| "C:\\ProgramData".into());
    let Ok(rd) = std::fs::read_dir(format!("{base}\\Epic\\EpicGamesLauncher\\Data\\Manifests")) else {
        return vec![];
    };
    rd.flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "item"))
        .filter_map(|e| {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(e.path()).ok()?).ok()?;
            let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
            let (name, dir, app) = (s("DisplayName")?, s("InstallLocation")?, s("AppName")?);
            let g = from_folder(
                &format!("epic:{app}"),
                &name,
                Store::Epic,
                Path::new(&dir),
                format!("com.epicgames.launcher://apps/{app}?action=launch&silent=true"),
            );
            (!g.processes.is_empty()).then_some(g)
        })
        .collect()
}

// ───────────────────────── Programmes Windows ─────────────────────────

/// Dossier d'un programme installé, cherché par son nom affiché.
fn installed_folder(needles: &[&str]) -> Option<PathBuf> {
    let places = [
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_CURRENT_USER, "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
    ];
    for (hive, path) in places {
        let Ok(k) = RegKey::predef(hive).open_subkey(path) else { continue };
        for sub in k.enum_keys().flatten() {
            let Ok(s) = k.open_subkey(&sub) else { continue };
            let name = s.get_value::<String, _>("DisplayName").unwrap_or_default().to_lowercase();
            if name.is_empty() || !needles.iter().any(|n| name.contains(n)) {
                continue;
            }
            for v in ["InstallLocation", "InstallPath", "DisplayIcon", "UninstallString"] {
                let raw = s.get_value::<String, _>(v).unwrap_or_default();
                let raw = raw.trim().trim_matches('"').split("\",").next().unwrap_or("").to_string();
                let cut = raw.to_ascii_lowercase().find(".exe").map(|i| raw[..i + 4].to_string()).unwrap_or(raw);
                let p = PathBuf::from(cut.trim_matches('"'));
                let dir = if p.is_file() { p.parent().map(Path::to_path_buf) } else { Some(p) };
                let system = |d: &Path| d.to_string_lossy().to_lowercase().contains("\\windows\\");
                if let Some(d) = dir.filter(|d| d.is_dir() && d.components().count() > 2 && !system(&d.join(""))) {
                    return Some(d);
                }
            }
        }
    }
    None
}

fn drives() -> Vec<String> {
    ('C'..='H').map(|c| format!("{c}:\\")).filter(|d| Path::new(d).is_dir()).collect()
}

/// Cherche un dossier parmi des emplacements habituels, sur tous les disques.
fn usual_folder(subpaths: &[&str]) -> Option<PathBuf> {
    drives().iter().flat_map(|d| subpaths.iter().map(move |s| Path::new(d).join(s))).find(|p| p.is_dir())
}

/// Jeu vide, le temps que la recherche se termine.
pub fn none() -> Game {
    missing("", "", false, &[])
}

fn missing(id: &str, name: &str, protected: bool, processes: &[&str]) -> Game {
    Game {
        id: id.into(),
        name: name.into(),
        store: Store::Other,
        target: String::new(),
        args: String::new(),
        processes: processes.iter().map(|s| s.to_string()).collect(),
        main_exes: vec![],
        protected,
        custom: false,
        hero: String::new(),
        cover: String::new(),
        icon: String::new(),
    }
}

fn first_exe(root: &Path, names: &[&str]) -> Option<PathBuf> {
    names.iter().map(|n| root.join(n)).find(|p| p.is_file()).or_else(|| {
        std::fs::read_dir(root).ok()?.flatten().filter(|e| e.path().is_dir()).find_map(|e| {
            names.iter().map(|n| e.path().join(n)).find(|p| p.is_file())
        })
    })
}

fn wuthering_waves() -> Game {
    const PROCS: &[&str] = &["Client-Win64-Shipping.exe", "Wuthering Waves.exe"];
    let mut g = missing("wuwa", "Wuthering Waves", true, PROCS);
    let root = installed_folder(&["wuthering waves"])
        .or_else(|| usual_folder(&["Wuthering Waves", "Program Files\\Wuthering Waves", "Games\\Wuthering Waves"]));
    if let Some(root) = root {
        if let Some(l) = first_exe(&root, &["launcher.exe", "Wuthering Waves.exe"]) {
            g.target = text(&l);
            g.main_exes = scan(&root)
                .exes
                .iter()
                .filter(|(p, _)| PROCS.contains(&file_name(p).as_str()))
                .map(|(p, _)| text(p))
                .collect();
            let own = root.join("Wuthering Waves.exe");
            let deep = root.join("Wuthering Waves Game\\Wuthering Waves.exe");
            g.icon = [own, deep].iter().find(|p| p.is_file()).map(|p| text(p)).unwrap_or_default();
            g.hero = or_else(local_art(&root), || {
                latest_picture(&[root.join("Wuthering Waves Game\\Client\\Saved\\ScreenShot"), root.join("Client\\Saved\\ScreenShot")])
            });
        }
    }
    g
}

fn seven_deadly_sins() -> Game {
    let g = missing("7ds", "The Seven Deadly Sins: Origin", true, &[]);
    let root = installed_folder(&["seven deadly sins: origin", "seven deadly sins origin", "7ds origin", "7ds: origin"]);
    let Some(root) = root else { return g };
    let mut f = from_folder(&g.id, &g.name, Store::Other, &root, String::new());
    f.protected = true;
    // Le lanceur est à la racine, le jeu lui-même est le plus gros programme.
    let launcher = first_exe(&root, &["launcher.exe", "Launcher.exe"]).or_else(|| f.main_exes.first().map(PathBuf::from));
    f.target = launcher.map(|p| text(&p)).unwrap_or_default();
    f.processes.retain(|p| !p.to_lowercase().contains("launcher"));
    f.hero = local_art(&root);
    f
}

fn valorant() -> Game {
    const EXE: &str = "VALORANT-Win64-Shipping.exe";
    let mut g = missing("valorant", "VALORANT", true, &[EXE]);
    let data = std::env::var("PROGRAMDATA").unwrap_or_else(|_| "C:\\ProgramData".into());
    let client = std::fs::read_to_string(format!("{data}\\Riot Games\\RiotClientInstalls.json"))
        .ok()
        .and_then(|c| serde_json::from_str::<serde_json::Value>(&c).ok())
        .and_then(|v| ["rc_default", "rc_live"].iter().find_map(|k| v.get(*k)?.as_str().map(PathBuf::from)))
        .filter(|p| p.is_file());
    let client = client.or_else(|| {
        usual_folder(&["Riot Games\\Riot Client"]).map(|d| d.join("RiotClientServices.exe")).filter(|p| p.is_file())
    });
    // Le client Riot seul (League of Legends…) ne suffit pas : il faut le jeu.
    let live = std::fs::read_to_string(format!(
        "{data}\\Riot Games\\Metadata\\valorant.live\\valorant.live.product_settings.yaml"
    ))
    .ok()
    .and_then(|c| {
        c.lines()
            .find_map(|l| l.trim().strip_prefix("product_install_full_path:").map(|v| v.trim().trim_matches('"').to_string()))
    })
    .map(PathBuf::from)
    .filter(|p| p.is_dir())
    .or_else(|| usual_folder(&["Riot Games\\VALORANT\\live"]));
    if let (Some(c), Some(live)) = (client, live) {
        g.target = text(&c);
        g.args = "--launch-product=valorant --launch-patchline=live".into();
        let exe = live.join("ShooterGame\\Binaries\\Win64").join(EXE);
        let icon = live.join("VALORANT.exe");
        g.main_exes = [exe, icon].iter().filter(|p| p.is_file()).map(|p| text(p)).collect();
        g.hero = local_art(&live);
    }
    g
}

fn roblox() -> Game {
    const EXE: &str = "RobloxPlayerBeta.exe";
    let mut g = missing("roblox", "Roblox", true, &[EXE]);
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let roots = ["Roblox", "Bloxstrap", "Fishstrap"].map(|r| PathBuf::from(&local).join(r).join("Versions"));
    let mut found: Vec<PathBuf> = roots
        .iter()
        .filter_map(|r| std::fs::read_dir(r).ok())
        .flat_map(|rd| rd.flatten())
        .map(|e| e.path().join(EXE))
        .filter(|p| p.is_file())
        .collect();
    found.sort_by_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    if !found.is_empty() {
        // Le raccourci du menu Démarrer est ce que tu ouvrirais toi-même.
        let app = std::env::var("APPDATA").unwrap_or_default();
        let link = format!("{app}\\Microsoft\\Windows\\Start Menu\\Programs\\Roblox\\Roblox Player.lnk");
        let handler = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Classes\\roblox").is_ok();
        g.target = if Path::new(&link).is_file() {
            link
        } else if handler {
            "roblox://".into()
        } else {
            text(&found[0])
        };
        g.main_exes = found.iter().take(2).map(|p| text(p)).collect();
        let places = [("USERPROFILE", "Pictures"), ("OneDrive", "Pictures"), ("OneDrive", "Images")];
        let shots: Vec<PathBuf> =
            places.iter().filter_map(|(v, d)| Some(PathBuf::from(std::env::var(v).ok()?).join(d).join("Roblox"))).collect();
        g.hero = latest_picture(&shots);
    }
    g
}

fn tlauncher() -> Game {
    let mut g = missing("tlauncher", "TLauncher", false, &["javaw.exe", "java.exe"]);
    let app = std::env::var("APPDATA").unwrap_or_default();
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let exe = [format!("{app}\\.minecraft\\TLauncher.exe"), format!("{app}\\TLauncher\\TLauncher.exe")]
        .into_iter()
        .chain(["Desktop", "Downloads"].iter().map(|d| format!("{home}\\{d}\\TLauncher.exe")))
        .find(|p| Path::new(p).is_file());
    if let Some(e) = exe {
        let mut java: Vec<String> = [format!("{app}\\.minecraft\\runtime"), format!("{app}\\.tlauncher")]
            .iter()
            .flat_map(|r| scan(Path::new(r)).exes)
            .filter(|(p, _)| file_name(p).eq_ignore_ascii_case("javaw.exe"))
            .map(|(p, _)| text(&p))
            .take(4)
            .collect();
        java.insert(0, e.clone());
        g.main_exes = java;
        g.target = e;
        // Son propre logo, « TL ». Le programme, lui, porte un bloc de Minecraft.
        let logo = format!("{app}\\.minecraft\\libraries\\tlicon.ico");
        if Path::new(&logo).is_file() {
            g.icon = logo;
        }
        g.hero = latest_picture(&[PathBuf::from(format!("{app}\\.minecraft\\screenshots"))]);
    }
    g
}

/// Cherche tous les jeux. Peut prendre quelques secondes : à lancer à part.
/// Jeux que l'appli connaît d'avance : programmes, images et anticheat. Elle ne montre que ceux
/// qui sont sur ce PC.
fn known() -> [(Game, fn(&str) -> bool); 5] {
    [
        (wuthering_waves(), |n| n.contains("wuthering waves")),
        (seven_deadly_sins(), |n| n.contains("seven deadly sins") && n.contains("origin")),
        (valorant(), |n| n == "valorant"),
        (roblox(), |n| n == "roblox"),
        (tlauncher(), |n| n.contains("tlauncher")),
    ]
}

/// Le jeu connu à qui appartient ce programme, quand on l'ajoute à la main.
pub fn known_for(exe: &Path) -> Option<Game> {
    let own = file_name(exe);
    // Java fait tourner bien d'autres jeux que Minecraft.
    if own.to_lowercase().starts_with("java") {
        return None;
    }
    known().into_iter().map(|k| k.0).find(|g| g.processes.iter().any(|p| p.eq_ignore_ascii_case(&own)))
}

/// Parmi les jeux trouvés, celui de ce programme.
pub fn same<'a>(exe: &Path, found: &'a [Game]) -> Option<&'a Game> {
    let known = known_for(exe).map(|g| g.id);
    let place = |p: &str| Path::new(p).parent().map(|d| text(d).to_lowercase());
    let here = place(&text(exe));
    found.iter().find(|g| known.as_ref() == Some(&g.id) || here.is_some() && g.main_exes.iter().chain((g.store != Store::Steam).then_some(&g.target)).any(|p| p.contains('\\') && place(p) == here))
}

pub fn detect() -> Vec<Game> {
    let steam = steam_root().map(|r| steam_games(&r)).unwrap_or_default();
    let epic = epic_games();
    let mut stores: Vec<Game> = steam.into_iter().chain(epic).collect();

    let mut favourites = vec![];
    for (mut g, same) in known() {
        // Steam déclare aussi ses jeux à Windows : le même serait trouvé deux fois.
        // On garde la version de Steam ou d'Epic, qui a les images.
        if let Some(i) = stores.iter().position(|s| same(&s.name.to_lowercase())) {
            let mut s = stores.remove(i);
            stores.retain(|x| x.name != s.name);
            let sure: Vec<String> = s.processes.iter().filter(|p| g.processes.iter().any(|k| k.eq_ignore_ascii_case(p))).cloned().collect();
            if !sure.is_empty() {
                s.processes = sure;
            } else if s.processes.iter().any(|p| !p.to_lowercase().contains("launcher")) {
                s.processes.retain(|p| !p.to_lowercase().contains("launcher"));
            }
            if s.icon.is_empty() {
                s.icon = g.icon;
            }
            g = Game { id: g.id, protected: g.protected || s.protected, ..s };
        }
        // Absent de ce PC, il n'aurait ni image ni programme : il n'a rien à faire dans la liste.
        if g.found() {
            favourites.push(g);
        }
    }
    stores.sort_by_key(|g| g.name.to_lowercase());
    favourites.extend(stores);
    favourites
}

/// Un anticheat est-il apparu depuis que ce jeu a été ajouté à la main ?
pub fn guarded(g: &Game) -> bool {
    g.protected || Path::new(&g.target).parent().is_some_and(anticheat_above)
}

/// Essai sur de vrais dossiers : l'anticheat à la racine du jeu, le programme tout au fond.
pub fn guard_check() -> bool {
    let t = std::env::temp_dir().join(format!("pleinregime-jeux-{}", std::process::id())).join("Jeux");
    let deep = |g: &str| t.join(g).join("Nova").join("Binaries").join("Win64");
    let (with, without) = (deep("Avec"), deep("Sans"));
    let ok = std::fs::create_dir_all(&with).is_ok()
        && std::fs::create_dir_all(&without).is_ok()
        && std::fs::create_dir_all(t.join("Avec").join("EasyAntiCheat")).is_ok()
        && std::fs::write(with.join("Nova-Win64-Shipping.exe"), b"").is_ok()
        && std::fs::write(without.join("Nova-Win64-Shipping.exe"), b"").is_ok()
        && from_exe(&with.join("Nova-Win64-Shipping.exe")).protected
        && !from_exe(&without.join("Nova-Win64-Shipping.exe")).protected;
    let _ = std::fs::remove_dir_all(t.parent().unwrap_or(&t));
    ok
}

/// Dossiers techniques : ils ne portent pas le nom du jeu.
const PLUMBING: &[&str] = &[
    "binaries", "win64", "win32", "win_x64", "win_x86", "x64", "x86", "bin", "bin64", "bin32", "game", "client", "content", "live",
    "retail", "release", "build", "system", "windowsnoeditor", "windows", "app", "main",
];
/// Noms trop vagues, ou ceux du moteur du jeu : ils désigneraient un autre jeu.
const VAGUE: &[&str] = &[
    "game", "client", "launcher", "start", "play", "main", "app", "shipping", "application", "unity", "unityplayer", "unrealengine",
    "bootstrappackagedgame", "electron", "nwjs", "javatmplatform", "godotengine", "gamemaker", "default", "jeu", "lanceur",
];

/// Un nom qui peut désigner un seul jeu.
fn telling(name: &str) -> bool {
    let p = plain(name);
    p.chars().count() >= 3 && !VAGUE.iter().any(|v| p == *v || p.starts_with("javatm") || p.starts_with("microsoftwindows"))
}

/// « RocketLeague-Win64-Shipping » devient « Rocket League ».
fn readable(stem: &str) -> String {
    let mut s = stem.to_string();
    for end in ["-shipping", "_shipping", "-win64", "_win64", "win64", "-win32", "_x64", "-x64", "x64", "_x86", "_dx11", "_dx12", "-dx11", "-dx12", "launcher", "client"] {
        let low = s.to_ascii_lowercase();
        if low.ends_with(end) && low.len() > end.len() {
            s.truncate(s.len() - end.len());
        }
    }
    let mut out = String::new();
    let mut last = ' ';
    for c in s.chars().map(|c| if matches!(c, '_' | '-' | '.') { ' ' } else { c }) {
        let word = last.is_lowercase() && c.is_uppercase();
        let number = last.is_alphabetic() && c.is_ascii_digit();
        if (word || number) && last != ' ' {
            out.push(' ');
        }
        out.push(c);
        last = c;
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.is_empty() { stem.to_string() } else { out }
}

/// Dossiers qui portent le nom du jeu. Celui du dessus n'en fait jamais partie : son nom
/// peut être personnel.
fn homes(path: &Path) -> Vec<String> {
    // Un jeu Unreal est rangé dans `Jeu\Projet\Binaries\Win64` : les deux premiers comptent.
    let unreal = path.ancestors().skip(1).take(2).any(|d| file_name(d).eq_ignore_ascii_case("binaries"));
    let home = std::env::var("USERPROFILE").unwrap_or_default().to_lowercase();
    let folders = path
        .ancestors()
        .skip(1)
        .take_while(|d| d.parent().is_some() && !SHELVES.contains(&file_name(d).to_lowercase().as_str()) && text(d).to_lowercase() != home)
        .map(file_name)
        .filter(|n| !PLUMBING.contains(&n.to_lowercase().as_str()))
        .take(if unreal { 2 } else { 1 });
    folders.map(|n| readable(&n)).collect()
}

/// Le nom à afficher : celui que le programme se donne, sinon celui de son fichier ou, s'il
/// ne dit rien (« launcher »), celui de son dossier.
fn title(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let own = win::version_text(&text(path), "ProductName").map(|n| n.replace(['™', '®', '©'], "")).map(|n| n.trim().to_string());
    // Un nom tout collé, comme « rocketleague », n'apprend rien de plus que le fichier.
    let file = readable(&stem);
    own.filter(|n| telling(n) && plain(n) != plain(&stem))
        .or_else(|| telling(&file).then(|| file.clone()))
        .or_else(|| homes(path).into_iter().find(|n| telling(n)))
        .unwrap_or(file)
}

/// Noms sous lesquels chercher ce jeu, du plus sûr au moins sûr.
pub fn names(g: &Game) -> Vec<String> {
    let mut out = vec![g.name.clone()];
    let path = Path::new(&g.target);
    if g.store == Store::Other && path.is_file() {
        out.push(title(path));
        out.push(readable(&path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()));
        out.extend(homes(path));
    }
    let mut seen = HashSet::new();
    out.retain(|n| telling(n) && seen.insert(plain(n)));
    out
}

/// Numéro Steam laissé par le jeu à côté de son programme. 480 est celui des essais.
pub fn steam_number(g: &Game) -> Option<String> {
    let path = Path::new(&g.target);
    if !path.is_file() {
        return None;
    }
    let near = path.ancestors().skip(1).take(4).take_while(|d| d.parent().is_some() && !SHELVES.contains(&file_name(d).to_lowercase().as_str()));
    let id = near.filter_map(|d| std::fs::read_to_string(d.join("steam_appid.txt")).ok()).next()?;
    let id = id.trim().to_string();
    ((2..=9).contains(&id.len()) && id != "480" && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// Le même titre, à la casse, aux espaces et aux symboles près. « ELDEN RING NIGHTREIGN » n'est
/// pas « ELDEN RING ».
pub fn same_title(a: &str, b: &str) -> bool {
    let (a, b) = (plain(a), plain(b));
    !a.is_empty() && a == b
}

pub fn names_check() -> bool {
    readable("RocketLeague-Win64-Shipping") == "Rocket League"
        && readable("Cyberpunk2077") == "Cyberpunk 2077"
        && readable("FortniteClient-Win64-Shipping") == "Fortnite"
        && readable("eldenring") == "eldenring"
        && readable("Client-Win64-Shipping") == "Client"
        && !telling("Client")
        && !telling("Java(TM) Platform SE 8")
        && !telling("b1")
        && telling("Hades II")
        && same_title("ELDEN RING™", "eldenring")
        && !same_title("ELDEN RING NIGHTREIGN", "Elden Ring")
}

/// Jeu ajouté à la main à partir de son programme.
pub fn from_exe(path: &Path) -> Game {
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = path.parent().unwrap_or(path);
    // Un programme posé dans Téléchargements ou sur le bureau : on ne fouille pas autour.
    let generic = ["downloads", "téléchargements", "desktop", "bureau", "documents"]
        .contains(&file_name(folder).to_lowercase().as_str());
    let mut g = from_folder(&format!("exe:{}", text(path).to_lowercase()), &name, Store::Other, folder, text(path));
    let own = file_name(path);
    if generic {
        g.processes.clear();
        g.main_exes.clear();
        g.protected = false;
    } else {
        g.hero = local_art(folder);
        g.protected |= anticheat_above(folder);
    }
    g.processes.retain(|p| !p.eq_ignore_ascii_case(&own));
    g.processes.insert(0, own);
    g.main_exes.insert(0, text(path));
    g.main_exes.dedup();
    g.custom = true;
    g.name = title(path);
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_les_fichiers_steam() {
        let c = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Jeux\\\\Steam\"\n\t}\n}";
        assert_eq!(vdf_values(c, "path"), vec!["D:\\Jeux\\Steam"]);
        assert!(vdf_values(c, "0").is_empty());
    }
}
