//! Images en plus : mise à l'échelle (DLSS, FSR, XeSS) et génération d'images.
//!
//! On regarde seulement les noms des fichiers livrés avec le jeu. Rien n'est
//! installé, modifié ni ajouté dans le jeu.

use crate::langue::mot;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::games::Game;
use crate::history::Play;
use crate::limits::Cause;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub dlss: bool,
    pub dlss_frames: bool,
    pub fsr: bool,
    pub fsr_frames: bool,
    pub xess: bool,
}

impl Found {
    fn see(&mut self, file: &str) {
        let has = |s: &str| file.contains(s);
        self.dlss |= has("nvngx_dlss.dll") || has("sl.dlss.dll");
        self.dlss_frames |= has("nvngx_dlssg.dll") || has("sl.dlss_g.dll");
        self.fsr |= has("ffx_fsr") || has("amd_fidelityfx");
        self.fsr_frames |= has("ffx_frameinterpolation") || has("fidelityfx_framegeneration");
        self.xess |= has("libxess.dll");
    }
    fn names(&self) -> Vec<&'static str> {
        [(self.dlss, "DLSS"), (self.fsr, "FSR"), (self.xess, "XeSS")].into_iter().filter(|x| x.0).map(|x| x.1).collect()
    }
}

/// Dossier du jeu, retrouvé à partir de son programme principal.
fn folder(g: &Game) -> Option<PathBuf> {
    let exe = PathBuf::from(g.main_exes.first().or_else(|| (!g.target.contains("://")).then_some(&g.target))?);
    let low = exe.to_string_lossy().to_ascii_lowercase();
    // Steam : le dossier juste sous « common ».
    if let Some(i) = low.find("\\steamapps\\common\\") {
        let from = i + "\\steamapps\\common\\".len();
        let end = low[from..].find('\\').map_or(low.len(), |e| from + e);
        return Some(PathBuf::from(&exe.to_string_lossy()[..end]));
    }
    // Moteur Unreal : …\Jeu\Binaries\Win64\programme.exe
    let deep = low.contains("\\binaries\\win");
    exe.ancestors().nth(if deep { 4 } else { 1 }).map(Path::to_path_buf)
}

/// Cherche les fichiers des techniques connues, en deux secondes au plus.
pub fn look(g: &Game) -> Found {
    let mut f = Found::default();
    let Some(root) = folder(g).filter(|r| r.components().count() > 2) else { return f };
    let start = Instant::now();
    let mut todo = vec![(root, 0)];
    while let Some((dir, depth)) = todo.pop() {
        if start.elapsed() > Duration::from_secs(2) {
            break;
        }
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            match e.file_type() {
                Ok(t) if t.is_dir() && depth < 10 => todo.push((e.path(), depth + 1)),
                Ok(t) if t.is_file() && name.ends_with(".dll") => f.see(&name),
                _ => {}
            }
        }
    }
    f
}

/// Jeux où une image inventée fait perdre : elle arrive avec un temps de retard.
pub fn competitive(g: &Game) -> bool {
    const STEAM: &[&str] = &["730", "570", "578080", "1172470", "252950", "359550", "2357570", "2767030", "2073850", "440", "236390", "1938090"];
    const NAMES: &[&str] = &["valorant", "fortnite", "league of legends", "counter-strike", "overwatch", "apex legends", "rocket league", "rainbow six", "call of duty", "marvel rivals"];
    let n = g.name.to_lowercase();
    matches!(g.id.as_str(), "valorant" | "roblox")
        || g.id.strip_prefix("steam:").is_some_and(|id| STEAM.contains(&id))
        || NAMES.iter().any(|x| n.contains(x))
}

/// Génération de la carte RTX : 20, 30, 40, 50. Zéro sinon.
fn rtx(card: &str) -> u32 {
    let Some(i) = card.find("RTX ") else { return 0 };
    let n: String = card[i + 4..].chars().take_while(char::is_ascii_digit).collect();
    // « RTX 3060 » a quatre chiffres ; « RTX 6000 » est une carte de travail.
    if n.len() == 4 { n[..2].parse().ok().filter(|g| (20..=90).contains(g) && g % 10 == 0 && *g != 60).unwrap_or(0) } else { 0 }
}

/// Technique à choisir dans ce jeu, avec cette carte.
pub fn pick(card: &str, f: &Found) -> Option<&'static str> {
    if f.dlss && rtx(card) > 0 {
        Some("DLSS")
    } else if f.fsr {
        Some("FSR")
    } else {
        f.xess.then_some("XeSS")
    }
}

/// Lignes à montrer : (sujet, conseil).
pub fn advice(g: &Game, card: &str, f: &Found, last: Option<&Play>) -> Vec<(&'static str, String)> {
    let gen = rtx(card);
    let mut v: Vec<(&'static str, String)> = vec![];
    let names = f.names();
    if !names.is_empty() {
        v.push((mot("Trouvé dans le jeu", "Found in the game"), names.join(", ")));
    }
    // La mise à l'échelle ne soulage que la carte graphique.
    let limit = last.and_then(|p| p.limit.as_ref()).map(|l| l.cause);
    let useful = match limit {
        Some(Cause::Graphics | Cause::Watts | Cause::Heat | Cause::VideoMemory) => Some(mot("Oui : ta carte graphique était à fond", "Yes: your graphics card was at full load")),
        Some(Cause::Memory) => Some(mot("Peu : c'est la mémoire qui freine", "A little: memory is the limit")),
        Some(Cause::Processor) => Some(mot("Peu : c'est le processeur qui freine", "A little: the processor is the limit")),
        Some(Cause::Cap) => Some(mot("Non : le jeu est déjà à son plafond", "No: the game is already at its cap")),
        Some(Cause::Game) => Some(mot("Peu : la carte graphique n'était pas à fond", "A little: the graphics card was not at full load")),
        None => None,
    };
    if let (Some(u), false) = (useful, names.is_empty()) {
        v.push((mot("Mise à l'échelle utile pour toi ?", "Is upscaling useful for you?"), u.into()));
    }
    let frames = if competitive(g) {
        mot("Non : elle ajoute du retard, à éviter en compétition", "No: it adds delay, avoid it in competitive play")
    } else if f.dlss_frames && gen >= 40 {
        mot("DLSS, dès que tu dépasses 50 images par seconde", "DLSS, once you go over 50 frames per second")
    } else if f.fsr_frames {
        mot("FSR, dès que tu dépasses 50 images par seconde", "FSR, once you go over 50 frames per second")
    } else if f.dlss_frames && gen > 0 {
        mot("Pas sur ta carte : NVIDIA la réserve aux RTX 40 et 50", "Not on your card: NVIDIA keeps it for RTX 40 and 50")
    } else if gen >= 40 {
        mot("Smooth Motion, dans l'appli NVIDIA", "Smooth Motion, in the NVIDIA app")
    } else {
        mot("Pas dans ce jeu avec ta carte", "Not in this game with your card")
    };
    v.push((mot("Génération d'images", "Frame generation"), frames.into()));
    v
}

pub fn self_check() -> bool {
    let mut f = Found::default();
    ["nvngx_dlss.dll", "nvngx_dlssg.dll", "autre.dll"].iter().for_each(|n| f.see(n));
    let mut game = crate::games::none();
    game.main_exes = vec!["C:\\Steam\\steamapps\\common\\Mon Jeu\\Jeu\\Binaries\\Win64\\Jeu.exe".into()];
    let steam = folder(&game) == Some(PathBuf::from("C:\\Steam\\steamapps\\common\\Mon Jeu"));
    game.main_exes = vec!["C:\\Jeux\\Autre\\Jeu\\Binaries\\Win64\\Jeu.exe".into()];
    let unreal = folder(&game) == Some(PathBuf::from("C:\\Jeux\\Autre"));
    let frames = |card: &str| advice(&game, card, &f, None).last().map(|x| x.1.clone()).unwrap_or_default();
    f == Found { dlss: true, dlss_frames: true, ..Default::default() }
        && steam
        && unreal
        && rtx("NVIDIA GeForce RTX 3060 Laptop GPU") == 30
        && rtx("NVIDIA GeForce GTX 1650") == 0
        && frames("NVIDIA GeForce RTX 3060 Laptop GPU").starts_with("Pas sur ta carte")
        && frames("NVIDIA GeForce RTX 4060").starts_with("DLSS")
        && pick("NVIDIA GeForce RTX 3060 Laptop GPU", &f) == Some("DLSS")
        && pick("AMD Radeon RX 6600", &f).is_none()
}
