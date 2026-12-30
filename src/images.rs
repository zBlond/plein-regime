//! Habillage de chaque jeu : image de fond, verre dépoli, jaquette et couleur
//! d'accent, calculés une fois à partir de son image ou de son icône.

use eframe::egui::{Color32, ColorImage};
use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};

use crate::games::Game;
use crate::{art, win};

pub const ICON: u32 = 160;

#[derive(Clone)]
pub struct Look {
    pub id: String,
    pub icon: Option<ColorImage>,
    /// Image nette et entière de la grande carte. Lourde : préparée seulement pour
    /// le jeu affiché.
    pub hero: Option<ColorImage>,
    /// Où est le sujet de l'image, de 0 à 1 : c'est lui que le cadrage garde.
    pub focus: [f32; 2],
    /// `hero` n'est qu'un décor aux couleurs du jeu : son logo se pose dessus.
    pub scene: bool,
    /// Ce jeu n'a pas d'image large sur le PC : on peut aller chercher l'officielle.
    pub poor: bool,
    /// Fond de la fenêtre, et matière des cartes : le même, encore plus flou.
    pub backdrop: ColorImage,
    pub frost: ColorImage,
    pub accent: Color32,
    /// Couleur du tout haut de la fenêtre, pour la barre de titre.
    pub top: [u8; 3],
}

/// Mélange simple, comme celui de Windows. La conversion d'egui, elle, éclaircit beaucoup
/// ce qui est presque transparent : un fond invisible devient un carré pâle.
fn to_egui(i: &RgbaImage) -> ColorImage {
    let pixels = i.pixels().map(|p| {
        let m = |c: u8| ((c as u32 * p[3] as u32 + 127) / 255) as u8;
        Color32::from_rgba_premultiplied(m(p[0]), m(p[1]), m(p[2]), p[3])
    });
    ColorImage { size: [i.width() as usize, i.height() as usize], pixels: pixels.collect() }
}

fn open(path: &str) -> Option<RgbaImage> {
    if path.is_empty() {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    image::load_from_memory(&bytes).ok().map(|i| i.to_rgba8()).filter(|i| i.width() > 8 && i.height() > 8)
}

/// Un décor est plein : une image trouée est un morceau d'interface.
fn solid(i: &RgbaImage) -> bool {
    let holes = i.pixels().step_by(37).filter(|p| p[3] < 250).count();
    holes * 50 < i.pixels().len() / 37 + 1
}

/// Vide ce qu'on ne doit pas voir, et retire du bord le blanc d'un logo découpé sur fond
/// blanc : sinon, un carré pâle et un contour blanc apparaissent sur une carte sombre.
fn clean(i: &mut RgbaImage) {
    let empty = |p: &Rgba<u8>| p[3] < 8;
    let (mut white, mut all) = (0u32, 0u32);
    for p in i.pixels().filter(|p| empty(p)) {
        all += 1;
        white += (p[0] > 230 && p[1] > 230 && p[2] > 230) as u32;
    }
    let on_white = white * 2 > all;
    let before = i.clone();
    let (w, h) = (i.width() as i32, i.height() as i32);
    for (x, y, p) in i.enumerate_pixels_mut() {
        if empty(p) {
            *p = Rgba([0; 4]);
        } else if on_white && p[3] < 250 {
            // Couleur des voisins pleins, au lieu du blanc qui s'y est mêlé.
            let (mut sum, mut n) = ([0f32; 3], 0f32);
            for (dx, dy) in (-2..=2).flat_map(|a| (-2..=2).map(move |b| (a, b))) {
                let (u, v) = (x as i32 + dx, y as i32 + dy);
                if (0..w).contains(&u) && (0..h).contains(&v) {
                    let q = before.get_pixel(u as u32, v as u32);
                    if q[3] >= 250 {
                        let k = 1.0 / (dx * dx + dy * dy) as f32;
                        (0..3).for_each(|c| sum[c] += q[c] as f32 * k);
                        n += k;
                    }
                }
            }
            let near = |c: usize| sum[c] / n;
            // Un vrai reflet blanc sur un logo blanc reste ce qu'il est.
            if n > 0.0 && (0..3).any(|c| p[c] as f32 > near(c) + 24.0) {
                (0..3).for_each(|c| p[c] = near(c) as u8);
            }
        }
    }
}

/// Le logo dans sa plus grande taille, ramené à un carré net.
fn logo(path: &str) -> Option<RgbaImage> {
    let native = win::icon_file(path)
        .and_then(|b| image::load_from_memory_with_format(&b, image::ImageFormat::Ico).ok())
        .map(|i| i.to_rgba8())
        .filter(|i| i.width() >= 24 && i.pixels().any(|p| p[3] > 0));
    let mut i = native.or_else(|| RgbaImage::from_raw(ICON, ICON, win::exe_icon(path, ICON as i32)?))?;
    clean(&mut i);
    let k = ICON as f32 / i.width().max(i.height()) as f32;
    let (w, h) = ((i.width() as f32 * k).round().max(1.0) as u32, (i.height() as f32 * k).round().max(1.0) as u32);
    // La couleur pèse selon l'opacité : un point vide ne déteint pas sur le bord.
    let full: image::Rgba32FImage = image::ImageBuffer::from_fn(i.width(), i.height(), |x, y| {
        let [r, g, b, a] = i.get_pixel(x, y).0.map(|v| v as f32 / 255.0);
        Rgba([r * a, g * a, b * a, a])
    });
    let r = imageops::resize(&full, w, h, if k < 1.0 { FilterType::Lanczos3 } else { FilterType::CatmullRom });
    let mut out = RgbaImage::new(ICON, ICON);
    let (dx, dy) = ((ICON - w) / 2, (ICON - h) / 2);
    for (x, y, p) in r.enumerate_pixels() {
        let a = p[3].clamp(0.0, 1.0);
        if a > 0.004 {
            let c = |v: f32| (v / a * 255.0).round().clamp(0.0, 255.0) as u8;
            out.put_pixel(x + dx, y + dy, Rgba([c(p[0]), c(p[1]), c(p[2]), (a * 255.0).round() as u8]));
        }
    }
    Some(out)
}

fn icon_of(g: &Game) -> Option<RgbaImage> {
    // Un lien ou un raccourci n'a pas de logo ; le client Riot aurait le sien, pas celui du jeu.
    let own = !g.target.contains("://") && !g.target.ends_with(".lnk") && g.id != "valorant";
    let list = std::iter::once(&g.icon).chain(own.then_some(&g.target)).chain(g.main_exes.iter().rev());
    list.filter(|p| !p.is_empty()).find_map(|p| logo(p))
}

/// Remplit w × h sans déformer, en coupant ce qui dépasse.
fn cover_fit(i: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let k = (w as f32 / i.width() as f32).max(h as f32 / i.height() as f32);
    let (cw, ch) = ((w as f32 / k) as u32, (h as f32 / k) as u32);
    let (cw, ch) = (cw.clamp(1, i.width()), ch.clamp(1, i.height()));
    let part = imageops::crop_imm(i, (i.width() - cw) / 2, (i.height() - ch) / 3, cw, ch).to_image();
    imageops::resize(&part, w, h, FilterType::Triangle)
}

fn hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let d = mx - mn;
    let h = if d < 1e-4 {
        0.0
    } else if mx == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, if mx > 0.0 { d / mx } else { 0.0 }, mx)
}

fn rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let f = |n: f32| {
        let k = (n + h) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0)]
}

/// Teinte dominante parmi les couleurs franches. Rien si l'image est grise.
fn dominant(i: &RgbaImage) -> Option<(f32, f32)> {
    let small = imageops::thumbnail(i, 48, 48);
    let mut bins = [(0f32, 0f32, 0f32, 0f32); 24]; // poids, cos, sin, saturation
    let mut all = 0f32;
    for Rgba([r, g, b, a]) in small.pixels() {
        let a = *a as f32 / 255.0;
        let (h, s, v) = hsv(*r as f32 / 255.0, *g as f32 / 255.0, *b as f32 / 255.0);
        all += a;
        let w = a * s * s * v;
        let x = &mut bins[((h * 24.0) as usize).min(23)];
        let t = h * std::f32::consts::TAU;
        *x = (x.0 + w, x.1 + w * t.cos(), x.2 + w * t.sin(), x.3 + w * s);
    }
    let best = bins.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    if best.0 < all * 0.012 {
        return None;
    }
    Some((best.2.atan2(best.1) / std::f32::consts::TAU, best.3 / best.0))
}

/// Accent lisible sur fond sombre, quelle que soit la teinte.
fn accent_from(h: f32, s: f32) -> Color32 {
    let s = s.clamp(0.5, 0.78);
    let mut v = 1.0f32;
    // Les bleus et violets paraissent sombres : on les éclaircit en les désaturant.
    let mut s = s;
    loop {
        let [r, g, b] = rgb(h, s, v);
        if 0.2126 * r.powf(2.2) + 0.7152 * g.powf(2.2) + 0.0722 * b.powf(2.2) >= 0.32 || s < 0.25 {
            return Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8);
        }
        s -= 0.04;
        v = 1.0;
    }
}

/// Jeu sans couleur franche : une teinte stable, tirée de son nom, pour que
/// chacun garde son ambiance.
fn neutral(g: &Game) -> (f32, f32) {
    if g.id.is_empty() {
        return (0.62, 0.55);
    }
    let h = g.id.bytes().fold(2_166_136_261u32, |h, b| (h ^ b as u32).wrapping_mul(16_777_619));
    ([0.55, 0.62, 0.70, 0.78, 0.92, 0.04, 0.44, 0.50][(h >> 7) as usize % 8], 0.6)
}

/// Jeu sans image : un dégradé sombre et calme dans sa teinte, rien de plus.
fn plain(w: u32, h: u32, hue: f32, sat: f32) -> RgbaImage {
    let (top, bottom) = (rgb(hue, (sat * 0.8).clamp(0.3, 0.6), 0.26), rgb(hue, 0.45, 0.075));
    RgbaImage::from_fn(w, h, |_, y| {
        let t = (y as f32 / (h - 1) as f32).powf(0.75);
        let c: [u8; 3] = std::array::from_fn(|i| ((top[i] + (bottom[i] - top[i]) * t) * 255.0) as u8);
        Rgba([c[0], c[1], c[2], 255])
    })
}

/// Fond d'une couleur choisie, sans image : deux lueurs douces dans le noir. Renvoie le
/// fond, la matière des cartes, et la couleur du fond uni.
pub fn teinte(c: Color32) -> (ColorImage, ColorImage, Color32) {
    let (h, s, _) = hsv(c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0);
    let s = (s * 1.05).clamp(0.45, 0.85);
    let (w, ht) = (256u32, 174u32);
    let lueur = |u: f32, v: f32, x: f32, y: f32, r: f32| (1.0 - (((u - x) * 1.3).powi(2) + (v - y).powi(2)).sqrt() / r).max(0.0).powi(2);
    let mut base = RgbaImage::from_fn(w, ht, |x, y| {
        let (u, v) = (x as f32 / (w - 1) as f32, y as f32 / (ht - 1) as f32);
        let (a, b) = (lueur(u, v, 0.12, 0.05, 1.25), lueur(u, v, 0.95, 0.95, 1.05));
        let (p, q) = (rgb(h, s, 0.05 + 0.44 * a), rgb(h + 0.045, s, 0.34 * b));
        let c: [u8; 3] = std::array::from_fn(|i| ((p[i] + q[i]).min(1.0) * 255.0) as u8);
        Rgba([c[0], c[1], c[2], 255])
    });
    let deep = imageops::fast_blur(&base, 18.0);
    tame(&mut base, 0.20);
    let frost = tone(&deep, rgb(h, (s * 0.8).clamp(0.3, 0.65), 0.34), 34.0, 60.0, 1.1);
    let [r, g, b] = rgb(h, s, 0.20).map(|v| (v * 255.0) as u8);
    (to_egui(&base), to_egui(&frost), Color32::from_rgb(r, g, b))
}

/// Ramène la luminosité moyenne sous `max` : le texte blanc doit rester lisible.
fn tame(i: &mut RgbaImage, max: f32) {
    let n = (i.width() * i.height()) as f32;
    let mean = i.pixels().map(|p| 0.3 * p[0] as f32 + 0.59 * p[1] as f32 + 0.11 * p[2] as f32).sum::<f32>() / n / 255.0;
    let k = (max / mean.max(0.01)).min(1.0);
    let cap = max * 2.3 * 255.0;
    for p in i.pixels_mut() {
        for c in 0..3 {
            let v = p[c] as f32 * k;
            // Genou doux : aucun point ne devient éblouissant.
            p[c] = if v > cap * 0.7 { cap * 0.7 + (v - cap * 0.7) * 0.35 } else { v } as u8;
        }
    }
}

fn light(c: &[f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

/// Garde les couleurs de l'image, mais range toute sa lumière entre `lo` et `hi` :
/// le texte se lit partout, et aucun coin ne devient noir ou éblouissant.
fn tone(i: &RgbaImage, own: [f32; 3], lo: f32, hi: f32, color: f32) -> RgbaImage {
    let mut out = i.clone();
    for p in out.pixels_mut() {
        // Une zone presque noire ou grise prend un peu de la teinte du jeu.
        let c: [f32; 3] = std::array::from_fn(|k| p[k] as f32 * 0.82 + own[k] * 255.0 * 0.18 + 2.0);
        let y = light(&c);
        let to = lo + (hi - lo) * (y / 110.0).min(1.0);
        let scale = color * to / y;
        for k in 0..3 {
            p[k] = (to + (c[k] - y) * scale).clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// L'image entière, sans la recadrer : la carte s'en charge, selon sa forme du moment.
fn hero_from(art: &RgbaImage) -> RgbaImage {
    const MAX: (u32, u32) = (1600, 900);
    let k = (MAX.0 as f32 / art.width() as f32).min(MAX.1 as f32 / art.height() as f32).min(1.0);
    let mut out = if k < 1.0 {
        imageops::resize(art, (art.width() as f32 * k) as u32, (art.height() as f32 * k) as u32, FilterType::Triangle)
    } else {
        art.clone()
    };
    out.pixels_mut().for_each(|p| p[3] = 255);
    out
}

/// Partie de l'image à montrer dans une carte : x, y, largeur et hauteur, de 0 à 1. La
/// plus grande possible, avec le sujet aux deux tiers de la largeur.
/// Les arrondis peuvent donner 1,0000001 : les bornes sont prises une par une, car
/// `clamp` arrête l'appli quand la plus grande passe sous la plus petite.
pub fn framing(card: [f32; 2], picture: [f32; 2], subject: [f32; 2]) -> [f32; 4] {
    let z = (card[0] / picture[0]).max(card[1] / picture[1]);
    let part = |i: usize| (card[i] / (picture[i] * z)).min(1.0);
    let (w, h) = (part(0), part(1));
    let start = |wanted: f32, size: f32| wanted.min(1.0 - size).max(0.0);
    [start(subject[0] - 0.66 * w, w), start(subject[1] - 0.5 * h, h), w, h]
}

/// Toutes les tailles de carte et d'image doivent donner un cadrage qui tient dans l'image.
pub fn self_check() -> bool {
    let pictures = [[1920.0, 620.0], [1600.0, 900.0], [1920.0, 1080.0], [1376.0, 720.0], [460.0, 215.0], [600.0, 900.0]];
    pictures.iter().all(|p| {
        (200..2600).step_by(3).all(|w| {
            (150..700).step_by(7).all(|h| {
                let [x, y, l, k] = framing([w as f32, h as f32], *p, [0.6, 0.4]);
                x >= 0.0 && y >= 0.0 && x + l <= 1.000_001 && y + k <= 1.000_001 && l > 0.0 && k > 0.0
            })
        })
    })
}

/// Centre de ce qui est détaillé. Un personnage a plus de contours qu'un ciel ou qu'un
/// mur. La gauche compte moins : le texte s'y pose.
pub fn focus(art: &RgbaImage) -> [f32; 2] {
    let (w, h) = (96u32, (96 * art.height() / art.width().max(1)).clamp(24, 96));
    let small = imageops::thumbnail(art, w, h);
    let (mut sum, mut at) = (0f32, [0f32; 2]);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let d = |a: (u32, u32), b: (u32, u32)| {
                (0..3).map(|c| (small.get_pixel(a.0, a.1)[c] as f32 - small.get_pixel(b.0, b.1)[c] as f32).abs()).sum::<f32>()
            };
            let e = d((x + 1, y), (x - 1, y)) + d((x, y + 1), (x, y - 1));
            let (u, v) = (x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32);
            let k = e * e * (0.3 + 0.7 * ((u - 0.25) / 0.35).clamp(0.0, 1.0));
            sum += k;
            at = [at[0] + k * u, at[1] + k * v];
        }
    }
    // Un peu plus haut que le centre du détail : c'est là que sont les visages.
    if sum < 1.0 { [0.6, 0.42] } else { [at[0] / sum, at[1] / sum - 0.04] }
}

/// Taille du décor quand il n'y a pas d'image.
const SCENE: (u32, u32) = (1120, 440);

/// Sans image officielle : les couleurs du jeu et son logo en grand, très flou. La
/// carte n'est jamais vide, et ne fait pas croire à une vraie image du jeu.
fn scenery(art: Option<&RgbaImage>, icon: Option<&RgbaImage>, hue: f32, sat: f32) -> RgbaImage {
    // Flou de toute façon : calculé au quart de la taille.
    let (w, h) = (SCENE.0 / 4, SCENE.1 / 4);
    let mut out = match art {
        Some(a) => cover_fit(a, w, h),
        None => {
            let (near, far) = (rgb(hue, sat.clamp(0.45, 0.75), 0.60), rgb(hue, 0.6, 0.16));
            RgbaImage::from_fn(w, h, |x, y| {
                let t = (0.8 * x as f32 / w as f32 + 0.2 * (1.0 - y as f32 / h as f32)).powf(1.5);
                let c: [u8; 3] = std::array::from_fn(|i| ((far[i] + (near[i] - far[i]) * t) * 255.0) as u8);
                Rgba([c[0], c[1], c[2], 255])
            })
        }
    };
    if let Some(l) = icon.filter(|_| art.is_none()) {
        let t = h * 2;
        let big = imageops::resize(l, t, t, FilterType::Triangle);
        imageops::overlay(&mut out, &big, (w - t * 7 / 10) as i64, -(h as i64) / 2);
    }
    // Un logo blanc prend la teinte du jeu, et n'éblouit pas derrière les boutons.
    let tint = rgb(hue, sat.clamp(0.5, 0.8), 0.62);
    for p in out.pixels_mut() {
        let c: [f32; 3] = std::array::from_fn(|k| p[k] as f32 * 0.55 + tint[k] * 255.0 * 0.45);
        let y = light(&c);
        let k = if y > 80.0 { (80.0 + (y - 80.0) * 0.4) / y } else { 1.0 };
        for i in 0..3 {
            p[i] = (c[i] * k) as u8;
        }
    }
    imageops::resize(&imageops::fast_blur(&out, 10.0), SCENE.0, SCENE.1, FilterType::Triangle)
}

pub fn prepare(g: &Game, chosen: Option<&str>, full: bool) -> Look {
    let icon = icon_of(g);
    let own = chosen.and_then(open);
    let picked = own.is_some();
    // Une jaquette étirée serait floue et coupée : elle ne donne que ses couleurs.
    let large = |a: &RgbaImage| art::wide(a.width(), a.height());
    let local = open(&g.hero).filter(solid);
    let (good, small) = match local {
        Some(i) if large(&i) => (Some(i), None),
        i => (None, i),
    };
    // Sans image à soi ni sur le PC, l'officielle : à demander, ou à rafraîchir si elle date.
    let good = own.or(good);
    let poor = good.is_none() && art::due(g);
    let good = good.or_else(|| open(&art::kept(g)));
    let art = good.or(small).or_else(|| open(&g.cover));
    let hue = art.as_ref().and_then(dominant).or_else(|| icon.as_ref().and_then(dominant));
    let (h, s) = hue.unwrap_or_else(|| neutral(g));

    let (w, ht) = (256, 174);
    let base = match art.as_ref() {
        Some(a) => imageops::fast_blur(&cover_fit(a, w, ht), 13.0),
        None => plain(w, ht, h, s),
    };
    let own = rgb(h, (s * 0.8).clamp(0.3, 0.65), 0.34);
    let deep = imageops::fast_blur(&base, 18.0);
    let mut backdrop = base;
    tame(&mut backdrop, 0.20);
    let frost = tone(&deep, own, 34.0, 60.0, 1.1);
    let vraie = art.as_ref().filter(|a| full && (picked || large(a)));
    let at = vraie.map_or([0.6, 0.45], focus);
    let hero = vraie.map(hero_from);
    let scene = full && hero.is_none() && !g.id.is_empty();
    let hero = hero.or_else(|| scene.then(|| scenery(art.as_ref(), icon.as_ref(), h, s)));
    // Ligne du haut, reprise par la barre de titre de Windows.
    let top = std::array::from_fn(|c| ((0..w).map(|x| backdrop.get_pixel(x, 0)[c] as u32).sum::<u32>() / w) as u8);
    Look {
        id: g.id.clone(),
        hero: hero.as_ref().map(to_egui),
        focus: at,
        scene,
        poor: poor && !g.id.is_empty(),
        icon: icon.as_ref().map(to_egui),
        backdrop: to_egui(&backdrop),
        frost: to_egui(&frost),
        accent: accent_from(h, s),
        top,
    }
}
