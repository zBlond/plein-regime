//! Dernier écran d'accueil, gardé sur le PC. À l'ouverture, il s'affiche dès la première
//! image, pendant que les jeux et leurs images sont relus à côté.

use eframe::egui::{Color32, ColorImage};
use image::{codecs::jpeg::JpegEncoder, ExtendedColorType, ImageFormat, RgbImage, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::config;
use crate::games::Game;
use crate::images::Look;

const FILE: &str = "ouverture.bin";
/// Change avec la façon de préparer les images : un ancien fichier est alors ignoré.
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Head {
    version: u32,
    id: String,
    focus: [f32; 2],
    scene: bool,
    accent: [u8; 3],
    top: [u8; 3],
    games: Vec<Game>,
    /// Longueur de chaque image, dans l'ordre : icône, bandeau, fond, verre. 0 : absente.
    sizes: [usize; 4],
}

fn png(i: &ColorImage) -> Option<Vec<u8>> {
    // Les points sont gardés tels qu'egui les a, opacité déjà comptée : rien ne change au retour.
    let raw: Vec<u8> = i.pixels.iter().flat_map(|c| c.to_array()).collect();
    let mut out = std::io::Cursor::new(vec![]);
    RgbaImage::from_raw(i.size[0] as u32, i.size[1] as u32, raw)?.write_to(&mut out, ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

fn jpg(i: &ColorImage) -> Option<Vec<u8>> {
    let raw: Vec<u8> = i.pixels.iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect();
    let mut out = vec![];
    JpegEncoder::new_with_quality(&mut out, 92).encode(&raw, i.size[0] as u32, i.size[1] as u32, ExtendedColorType::Rgb8).ok()?;
    Some(out)
}

fn open(b: &[u8]) -> Option<ColorImage> {
    let i = image::load_from_memory(b).ok()?;
    let size = [i.width() as usize, i.height() as usize];
    let pixels = match i {
        image::DynamicImage::ImageRgba8(i) => i.pixels().map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])).collect(),
        i => RgbImage::from(i).pixels().map(|p| Color32::from_rgb(p[0], p[1], p[2])).collect(),
    };
    Some(ColorImage { size, pixels })
}

fn pack(l: &Look, games: &[Game]) -> Option<Vec<u8>> {
    let some = |i: &Option<ColorImage>, f: fn(&ColorImage) -> Option<Vec<u8>>| i.as_ref().and_then(f).unwrap_or_default();
    let parts = [some(&l.icon, png), some(&l.hero, jpg), png(&l.backdrop)?, png(&l.frost)?];
    let head = Head {
        version: VERSION,
        id: l.id.clone(),
        focus: l.focus,
        scene: l.scene,
        accent: [l.accent.r(), l.accent.g(), l.accent.b()],
        top: l.top,
        games: games.to_vec(),
        sizes: [0, 1, 2, 3].map(|i: usize| parts[i].len()),
    };
    let head = serde_json::to_vec(&head).ok()?;
    let mut out = (head.len() as u32).to_le_bytes().to_vec();
    out.extend(head);
    parts.iter().for_each(|p| out.extend(p));
    Some(out)
}

fn unpack(b: &[u8], id: &str) -> Option<(Look, Vec<Game>)> {
    let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let h: Head = serde_json::from_slice(b.get(4..n.checked_add(4)?)?).ok()?;
    if h.version != VERSION || h.id != id {
        return None;
    }
    let mut at = 4 + n;
    let mut next = |len: usize| {
        let part = b.get(at..at.checked_add(len)?);
        at += len;
        part
    };
    let [icon, hero, backdrop, frost] = [next(h.sizes[0])?, next(h.sizes[1])?, next(h.sizes[2])?, next(h.sizes[3])?];
    let [r, g, bl] = h.accent;
    let look = Look {
        id: h.id,
        icon: open(icon),
        hero: open(hero),
        focus: h.focus,
        scene: h.scene,
        poor: false,
        backdrop: open(backdrop)?,
        frost: open(frost)?,
        accent: Color32::from_rgb(r, g, bl),
        top: h.top,
    };
    Some((look, h.games))
}

/// Garde l'écran de ce jeu et la liste des jeux. Lent : jamais dans le fil de la fenêtre.
pub fn keep(l: &Look, games: &[Game]) -> bool {
    let (tmp, dst) = (config::data_dir().join(format!("{FILE}.tmp")), config::data_dir().join(FILE));
    pack(l, games).is_some_and(|b| std::fs::write(&tmp, b).is_ok() && std::fs::rename(&tmp, &dst).is_ok())
}

/// L'écran gardé, si c'est bien celui de ce jeu et s'il est toujours sur le PC.
pub fn last(id: &str) -> Option<(Look, Vec<Game>)> {
    let (look, mut games) = unpack(&std::fs::read(config::data_dir().join(FILE)).ok()?, id)?;
    games.retain(|g| g.target.contains("://") || std::path::Path::new(&g.target).exists());
    games.iter().any(|g| g.id == id).then_some((look, games))
}

/// Ce qui suffit pour reconnaître le même écran, une fois tout relu.
pub struct Mark {
    focus: [f32; 2],
    scene: bool,
    accent: Color32,
    hero: Option<[usize; 2]>,
    icon: Option<ColorImage>,
    backdrop: ColorImage,
}

impl Mark {
    pub fn of(l: &Look) -> Mark {
        Mark { focus: l.focus, scene: l.scene, accent: l.accent, hero: l.hero.as_ref().map(|i| i.size), icon: l.icon.clone(), backdrop: l.backdrop.clone() }
    }

    pub fn fits(&self, l: &Look) -> bool {
        let same = |a: &ColorImage, b: &ColorImage| a.size == b.size && a.pixels == b.pixels;
        self.focus == l.focus
            && self.scene == l.scene
            && self.accent == l.accent
            && self.hero == l.hero.as_ref().map(|i| i.size)
            && self.icon.as_ref().zip(l.icon.as_ref()).map_or(self.icon.is_none() && l.icon.is_none(), |(a, b)| same(a, b))
            && same(&self.backdrop, &l.backdrop)
    }
}

/// Essai : un écran gardé revient à l'identique, et un fichier abîmé est refusé sans planter.
pub fn self_check() -> bool {
    let fill = |w: usize, h: usize, a: u8| ColorImage {
        size: [w, h],
        pixels: (0..w * h).map(|i| Color32::from_rgba_premultiplied((i % 200).min(a as usize) as u8, (i / 7 % 90).min(a as usize) as u8, 30.min(a), a)).collect(),
    };
    let g = Game { id: "jeu".into(), name: "Un jeu".into(), target: "steam://run/1".into(), ..crate::games::none() };
    let l = Look {
        id: "jeu".into(),
        icon: Some(fill(16, 16, 120)),
        hero: Some(fill(160, 90, 255)),
        focus: [0.61, 0.37],
        scene: false,
        poor: true,
        backdrop: fill(64, 40, 255),
        frost: fill(64, 40, 255),
        accent: Color32::from_rgb(255, 107, 87),
        top: [9, 8, 7],
    };
    let Some(b) = pack(&l, std::slice::from_ref(&g)) else { return false };
    let back = unpack(&b, "jeu").is_some_and(|(k, games)| Mark::of(&k).fits(&l) && k.frost.pixels == l.frost.pixels && k.top == l.top && games.len() == 1 && games[0].name == g.name);
    let other = unpack(&b, "autre").is_none();
    // Coupé n'importe où, ou avec des longueurs folles.
    let cut = (0..b.len()).step_by(97).all(|n| unpack(&b[..n], "jeu").is_none());
    let mad = unpack(&[255; 64], "jeu").is_none();
    back && other && cut && mad
}
