//! Réglages, profils par jeu, fichiers de l'appli.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::games::Game;
use crate::langue::Langue;
use crate::apps;
use crate::overlay::{self, Corner, Measure};
use crate::win;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub power: bool,
    pub close_apps: bool,
    pub slow_background: bool,
    pub free_memory: bool,
    pub game_mode: bool,
    pub priority: bool,
    pub gpu: bool,
    pub services: bool,
    pub effects: bool,
    pub downloads: bool,
    pub notifications: bool,
    pub reopen: bool,
}

impl Options {
    pub const MAX: Options = Options {
        power: true,
        close_apps: true,
        slow_background: true,
        free_memory: true,
        game_mode: true,
        priority: true,
        gpu: true,
        services: true,
        effects: true,
        downloads: true,
        notifications: true,
        reopen: true,
    };
    pub const BALANCED: Options = Options { close_apps: false, services: false, effects: false, ..Options::MAX };
}
impl Default for Options {
    fn default() -> Self {
        Options::MAX
    }
}

/// Ce qui change d'un jeu à l'autre.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub options: Options,
    /// Résolution pendant la partie. Vide : inchangée.
    pub resolution: Option<(u32, u32)>,
    pub second_screen_off: bool,
    /// Un navigateur qui pose une question en se fermant est arrêté comme à
    /// l'extinction du PC : ses onglets reviennent après la partie.
    pub force_browsers: bool,
    /// Applis dont le choix par défaut est inversé pour ce jeu.
    pub flipped_apps: BTreeSet<String>,
    /// Image de fond choisie à la main.
    pub image: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomApp {
    pub label: String,
    pub exe: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Accent {
    /// Tirée de l'image du jeu.
    #[default]
    Game,
    Red,
    Orange,
    Green,
    Blue,
    Violet,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Réglages de la version 1, repris comme point de départ des profils.
    pub options: Options,
    pub flipped_apps: BTreeSet<String>,
    pub resolution: Option<(u32, u32)>,

    pub selected: String,
    pub custom_games: Vec<Game>,
    /// Jeux trouvés que l'utilisateur a retirés de la liste.
    pub hidden_games: BTreeSet<String>,
    pub profiles: BTreeMap<String, Profile>,
    pub custom_apps: Vec<CustomApp>,
    pub accent: Accent,
    /// Thème transparent : on voit ce qu'il y a derrière la fenêtre.
    #[serde(alias = "light")]
    pub glass: bool,
    /// Dans ce thème, Windows floute ce qu'il y a derrière. Sinon, on le voit net.
    pub frosted: bool,
    pub sounds: bool,
    pub auto_boost: bool,
    pub autostart: bool,
    /// Fenêtre à la dernière fermeture : largeur, hauteur, en plein écran ou non.
    pub window: Option<(f32, f32, bool)>,
    /// Conseils que l'utilisateur ne veut plus voir.
    pub hidden_advice: BTreeSet<String>,
    /// Raccourci sur le Bureau, tenu à jour. Vide : pas encore créé.
    pub shortcut: Option<bool>,
    /// Fermée, l'appli reste près de l'horloge.
    pub tray: bool,
    /// Il a déjà été dit où elle se range.
    pub tray_told: bool,
    /// Overlay affiché de lui-même pendant les parties.
    pub overlay: bool,
    /// Autorisé aussi sur Valorant. Jamais sans que l'utilisateur l'ait demandé : son
    /// anticheat peut bloquer tout le PC.
    pub overlay_valorant: bool,
    /// Minecraft : F11 agrandit la fenêtre sans bordure, pour que l'overlay reste visible.
    pub borderless: bool,
    /// Son coin de l'écran, sa taille et ce qu'il montre.
    pub corner: Corner,
    pub overlay_scale: u32,
    pub shown: BTreeSet<Measure>,
    /// Opacité de son fond, en pour cent, et une mesure par ligne ou toutes côte à côte.
    pub overlay_opacity: u32,
    pub overlay_stacked: bool,
    /// Version remplacée par une mise à jour, à ranger une fois la nouvelle ouverte.
    pub previous: Option<PathBuf>,
    /// Taille de l'interface, en pour cent.
    pub scale: u32,
    pub language: Langue,
    /// Laisse en place, après la partie, les réglages de Windows qui ne gênent pas.
    pub keep: bool,
    /// Mesure montrée en direct à l'accueil : mémoire, processeur, carte graphique ou disque.
    pub watched: usize,
    /// Liste des parties repliée, dans l'historique.
    pub plays_hidden: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            options: Options::MAX,
            flipped_apps: BTreeSet::new(),
            resolution: None,
            selected: String::new(),
            custom_games: vec![],
            hidden_games: BTreeSet::new(),
            profiles: BTreeMap::new(),
            custom_apps: vec![],
            accent: Accent::Game,
            glass: false,
            frosted: true,
            sounds: true,
            auto_boost: false,
            autostart: false,
            window: None,
            hidden_advice: BTreeSet::new(),
            shortcut: None,
            tray: true,
            tray_told: false,
            overlay: true,
            overlay_valorant: false,
            borderless: true,
            corner: Corner::default(),
            overlay_scale: 100,
            shown: BTreeSet::from([Measure::Fps, Measure::Heat, Measure::Memory]),
            overlay_opacity: crate::overlay::OPACITY,
            overlay_stacked: false,
            previous: None,
            scale: 100,
            language: Langue::Fr,
            keep: false,
            watched: 0,
            plays_hidden: false,
        }
    }
}

impl Config {
    pub fn load() -> Config {
        let mut c: Config = load_json("reglages.json").unwrap_or_default();
        // Une appli ajoutée à la main, arrivée depuis dans la liste, n'y est pas deux fois.
        c.custom_apps.retain(|a| !apps::known(&a.exe));
        // La taille de l'overlay avait trois crans avant la 2.14.
        let v: serde_json::Value = load_json("reglages.json").unwrap_or_default();
        if v.get("overlay_scale").is_none() {
            c.overlay_scale = match v["overlay_size"].as_str() {
                Some("Large") => 130,
                _ => 100,
            };
        }
        c.overlay_scale = c.overlay_scale.clamp(*overlay::SIZES.start(), *overlay::SIZES.end());
        c
    }
    pub fn save(&self) {
        save_json("reglages.json", self);
    }
    pub fn profile(&self, id: &str) -> Profile {
        let mut p = self.profiles.get(id).cloned().unwrap_or_else(|| Profile {
            options: self.options,
            resolution: self.resolution,
            flipped_apps: self.flipped_apps.clone(),
            ..Default::default()
        });
        // Choisie avant pour un jeu qui la règle lui-même : elle ne compte plus.
        p.resolution = p.resolution.filter(|_| needs_resolution(id));
        p
    }
}

/// Roblox est le seul à ne pas avoir la résolution dans ses réglages.
pub fn needs_resolution(id: &str) -> bool {
    id == "roblox"
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    let d = PathBuf::from(base).join("PleinRegime");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Écrit à côté puis renomme : jamais de fichier à moitié écrit.
pub fn save_json<T: Serialize>(name: &str, v: &T) -> bool {
    let (tmp, dst) = (data_dir().join(format!("{name}.tmp")), data_dir().join(name));
    serde_json::to_vec_pretty(v).is_ok_and(|b| std::fs::write(&tmp, b).is_ok() && std::fs::rename(&tmp, &dst).is_ok())
}

/// Le même, sans mise en page : les listes de mesures prendraient sinon une ligne par nombre.
pub fn save_dense<T: Serialize>(name: &str, v: &T) -> bool {
    let (tmp, dst) = (data_dir().join(format!("{name}.tmp")), data_dir().join(name));
    serde_json::to_vec(v).is_ok_and(|b| std::fs::write(&tmp, b).is_ok() && std::fs::rename(&tmp, &dst).is_ok())
}

pub fn load_json<T: for<'a> Deserialize<'a>>(name: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(data_dir().join(name)).ok()?).ok()
}

pub const LOG: &str = "journal.txt";

/// Journal lisible, pour comprendre un souci sans deviner.
pub fn log(text: &str) {
    use std::io::Write;
    let path = data_dir().join(LOG);
    if path.metadata().is_ok_and(|m| m.len() > 400_000) {
        let _ = std::fs::rename(&path, data_dir().join("journal-ancien.txt"));
    }
    let t = win::now();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{:04}-{:02}-{:02} {:02}:{:02}  {text}", t.y, t.mo, t.d, t.h, t.mi);
    }
}
