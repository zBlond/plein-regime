//! Français ou anglais. Chaque texte est écrit dans les deux langues là où il sert.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Langue {
    #[default]
    Fr,
    En,
}

static ANGLAIS: AtomicBool = AtomicBool::new(false);

pub fn parler(l: Langue) {
    ANGLAIS.store(l == Langue::En, Ordering::Relaxed);
}

pub fn anglais() -> bool {
    ANGLAIS.load(Ordering::Relaxed)
}

/// Le texte dans la langue choisie : français, puis anglais.
pub fn mot(fr: &'static str, en: &'static str) -> &'static str {
    if anglais() { en } else { fr }
}

/// Comme `format!`, avec les deux langues.
#[macro_export]
macro_rules! dire {
    ($fr:literal, $en:literal $(, $a:expr)* $(,)?) => {
        if $crate::langue::anglais() { format!($en $(, $a)*) } else { format!($fr $(, $a)*) }
    };
}

/// Traduit les noms des listes fixes (programmes connus, fonctions de Windows) au moment de les
/// montrer. Ce qui n'y est pas, comme le nom d'une appli, revient tel quel.
pub fn fixe(fr: &str) -> &str {
    if !anglais() {
        return fr;
    }
    FIXES.iter().find(|f| f.0 == fr).map_or(fr, |f| f.1)
}

const FIXES: &[(&str, &str)] = &[
    ("Mémoire compressée", "Compressed memory"),
    ("Outil Capture", "Snipping Tool"),
    ("Windows y tasse ce qui sert peu", "Windows packs rarely used data there"),
    ("Machine virtuelle", "Virtual machine"),
    ("WSL, Docker ou l'appli Claude", "WSL, Docker or the Claude app"),
    ("WSL ou Docker", "WSL or Docker"),
    ("Bac à sable de Windows", "Windows Sandbox"),
    ("Docker ou l'appli Claude", "Docker or the Claude app"),
    ("À quitter avant de jouer", "Quit it before playing"),
    ("Antivirus de Windows", "Windows antivirus"),
    ("À laisser", "Leave it"),
    ("Services de Windows", "Windows services"),
    ("Affichage de Windows", "Windows display"),
    ("Explorateur et barre des tâches", "Explorer and taskbar"),
    ("Recherche de Windows", "Windows search"),
    ("Menu Démarrer", "Start menu"),
    ("Registre de Windows", "Windows registry"),
    ("Pages web intégrées", "Embedded web pages"),
    ("Widgets, Teams et d'autres s'en servent", "Used by Widgets, Teams and others"),
    ("Applis du Store", "Store apps"),
    ("Outil de développeur", "Developer tool"),
    ("Script ou outil ouvert", "Open script or tool"),
    ("Minecraft, le plus souvent", "Usually Minecraft"),
    ("Mobile connecté", "Phone Link"),
    ("Widgets Windows", "Windows Widgets"),
    ("préchargement", "preloading"),
    ("télémétrie", "telemetry"),
    ("indexation", "indexing"),
    ("transferts de Windows", "Windows transfers"),
    ("mises à jour", "updates"),
    ("Météo et actualités de la barre des tâches", "Weather and news in the taskbar"),
    ("Copilot au démarrage", "Copilot at startup"),
    ("L'assistant de Microsoft s'ouvre tout seul", "Microsoft's assistant opens on its own"),
    ("Edge en arrière-plan", "Edge in the background"),
    ("Préchargé même si tu ne l'ouvres jamais", "Preloaded even if you never open it"),
    ("Coupé : Edge se dira « géré par une organisation », c'est normal", "Turned off: Edge will say “managed by an organization”, that is normal"),
    ("Recherche web du menu Démarrer", "Web search in the Start menu"),
    ("Chaque mot tapé est aussi cherché sur Internet", "Every word you type is also searched online"),
    ("Coupée : le menu ne cherche plus que sur ton PC", "Turned off: the menu only searches your PC"),
    ("Pubs et applis suggérées", "Suggested ads and apps"),
    ("Windows en installe parfois sans demander", "Windows sometimes installs some without asking"),
    ("Envoi de statistiques à Microsoft", "Sending statistics to Microsoft"),
    ("Envoyées en fond, sans lien avec les mises à jour", "Sent in the background, unrelated to updates"),
    ("Chrome préchargé", "Chrome preloaded"),
    ("Avast Browser préchargé", "Avast Browser preloaded"),
    ("AVG Browser préchargé", "AVG Browser preloaded"),
    ("Brave préchargé", "Brave preloaded"),
    ("Actualités de Windows", "Windows news"),
];
