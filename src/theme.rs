//! Verre, relief, couleurs, polices et composants. Deux fonds : l'image du jeu, floue
//! et pleine, ou un vrai verre à travers lequel on voit le Bureau.

use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use eframe::egui::*;
use eframe::emath::GuiRounding;

use crate::sound::{self, Sound};

// ───────────────────────── Couleurs ─────────────────────────

pub const BLANC: Color32 = Color32::from_rgb(0xF5, 0xF6, 0xF8);
pub const NOIR: Color32 = Color32::from_rgb(0x12, 0x15, 0x1A);

/// Blanc transparent, dosé à l'œil.
pub fn blanc(a: u8) -> Color32 {
    Color32::from_rgba_premultiplied(a, a, a, a)
}

/// Texte secondaire.
pub fn discret() -> Color32 {
    blanc(190)
}

/// Texte secondaire posé sur un élément en relief, plus clair que la carte.
fn pose() -> Color32 {
    blanc(234)
}

pub fn alerte() -> Color32 {
    Color32::from_rgb(0xFF, 0x8A, 0x7A)
}

fn lumiere(c: Color32) -> f32 {
    let l = |v: u8| (v as f32 / 255.0).powf(2.2);
    0.2126 * l(c.r()) + 0.7152 * l(c.g()) + 0.0722 * l(c.b())
}

/// Texte lisible posé sur l'accent.
pub fn sur(c: Color32) -> Color32 {
    if lumiere(c) > 0.24 { NOIR } else { BLANC }
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)) as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

// ───────────────────────── Polices ─────────────────────────

// Six tailles de texte pour toute l'appli, pas une de plus.
/// Précision, légende.
pub const PETIT: f32 = 13.0;
/// Texte courant, boutons.
pub const TEXTE: f32 = 15.0;
/// Titre d'une carte.
pub const SECTION: f32 = 17.0;
/// Titre d'une fenêtre, nombre secondaire.
pub const MOYEN: f32 = 20.0;
/// Nombre qu'on vient lire.
pub const GROS: f32 = 26.0;
/// Nom du jeu, nombre principal d'une carte.
pub const GRAND: f32 = 36.0;

pub fn corps(t: f32) -> FontId {
    FontId::proportional(t)
}
pub fn moyen(t: f32) -> FontId {
    FontId::new(t, FontFamily::Name("moyen".into()))
}
pub fn fort(t: f32) -> FontId {
    FontId::new(t, FontFamily::Name("fort".into()))
}
pub fn gras(t: f32) -> FontId {
    FontId::new(t, FontFamily::Name("gras".into()))
}
pub fn picto(t: f32) -> FontId {
    FontId::new(t, FontFamily::Name("ico".into()))
}

/// Ce dont chaque composant a besoin pour se dessiner.
#[derive(Clone, Copy)]
pub struct Charte {
    pub accent: Color32,
    /// Fond du jeu, encore plus flou : la matière des cartes pleines.
    pub givre: TextureId,
    /// Reflet du haut des cartes de verre.
    pub modele: TextureId,
    pub ecran: Rect,
    /// Fumée du verre, de 0 à 1, quand on voit à travers la fenêtre.
    pub glace: Option<f32>,
}

/// Une vitre dessinée à cette image : là où l'on peut lire ce qu'il y a derrière.
#[derive(Clone, Copy)]
pub struct Vitre {
    pub cadre: Rect,
    /// Ce qu'on en voit : le reste est sorti de la page en défilant.
    pub vue: Rect,
    pub fumee: f32,
}

type Vitres = Arc<Vec<Vitre>>;

impl Charte {
    /// `fumees` : ce que demande chaque vitre, dans l'ordre où la page les dessine.
    pub fn poser(self, ctx: &Context, fumees: Arc<Vec<f32>>) {
        ctx.data_mut(|d| {
            d.insert_temp(Id::new("charte"), self);
            d.insert_temp(Id::new("fumées"), fumees);
            d.insert_temp(Id::new("vitres"), Vitres::default());
        });
    }
}
pub fn charte(ctx: &Context) -> Charte {
    ctx.data(|d| d.get_temp(Id::new("charte"))).unwrap_or(Charte {
        accent: Color32::WHITE,
        givre: TextureId::default(),
        modele: TextureId::default(),
        ecran: Rect::from_min_size(Pos2::ZERO, vec2(1.0, 1.0)),
        glace: None,
    })
}
pub fn vitres(ctx: &Context) -> Vec<Vitre> {
    ctx.data(|d| d.get_temp::<Vitres>(Id::new("vitres"))).map(|v| v.to_vec()).unwrap_or_default()
}

// Partagées avec l'overlay, qui écrit sans egui.
pub static ONEST_500: &[u8] = include_bytes!("../assets/onest-500.ttf");
pub static ONEST_700: &[u8] = include_bytes!("../assets/onest-700.ttf");
pub static LUCIDE: &[u8] = include_bytes!("../assets/icones.ttf");

pub fn install(ctx: &Context) {
    let mut f = FontDefinitions::empty();
    let mut add = |family: FontFamily, name: &str, bytes: &'static [u8]| {
        f.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
        f.families.insert(family, vec![name.into()]);
    };
    add(FontFamily::Proportional, "o400", include_bytes!("../assets/onest-400.ttf"));
    add(FontFamily::Name("moyen".into()), "o500", ONEST_500);
    add(FontFamily::Name("fort".into()), "o600", include_bytes!("../assets/onest-600.ttf"));
    add(FontFamily::Name("gras".into()), "o700", ONEST_700);
    add(FontFamily::Name("ico".into()), "ico", LUCIDE);
    f.families.insert(FontFamily::Monospace, vec!["o400".into()]);
    ctx.set_fonts(f);
    // Notre thème, quel que soit celui de Windows.
    ctx.set_theme(Theme::Dark);
    let mut v = Visuals::dark();
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = NOIR;
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_stroke = Stroke::new(1.0_f32, blanc(40));
    v.popup_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) };
    v.override_text_color = Some(BLANC);
    // Une zone désactivée s'assombrit.
    v.widgets.noninteractive.weak_bg_fill = NOIR;
    ctx.set_visuals_of(Theme::Dark, v.clone());
    ctx.set_visuals_of(Theme::Light, v);
    // La taille du texte suit celle de la fenêtre : pas de zoom au clavier en plus.
    ctx.options_mut(|o| {
        o.zoom_with_keyboard = false;
        // Un cran de molette avance autant que dans un navigateur.
        o.line_scroll_speed = 90.0;
    });
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.interaction.selectable_labels = false;
        // Dès qu'une page dépasse, la barre se voit, même sans y toucher. Elle se loge
        // dans la marge de droite : rien ne se décale quand elle apparaît.
        s.spacing.scroll = style::ScrollStyle {
            floating: true,
            bar_width: 7.0,
            floating_width: 7.0,
            floating_allocated_width: 0.0,
            bar_inner_margin: 2.0,
            bar_outer_margin: 2.0,
            handle_min_length: 48.0,
            foreground_color: true,
            dormant_background_opacity: 0.16,
            active_background_opacity: 0.16,
            interact_background_opacity: 0.24,
            dormant_handle_opacity: 0.62,
            active_handle_opacity: 0.78,
            interact_handle_opacity: 1.0,
            ..style::ScrollStyle::thin()
        };
    });
}

// ───────────────────────── Verre ─────────────────────────

const R_CARTE: u8 = 18;

/// Lumière la plus forte du modelé, tout en haut, et ombre la plus forte, tout en bas.
const EBLOUI: f32 = 84.0;
const NUIT: f32 = 92.0;

/// Reflet du haut des cartes : blanc en haut, rien en bas.
pub fn modele() -> ColorImage {
    const H: usize = 32;
    let pixels = (0..H).map(|y| modelage(y as f32 / (H - 1) as f32 - 1.0, 1.0));
    ColorImage { size: [1, H], pixels: pixels.collect() }
}

/// Anneau de couleur qui suit le bord d'une forme arrondie. Chaque couche : sa distance
/// au bord (dehors si positive) et son décalage vers le bas. La couleur dépend de la
/// direction : c'est ce qui permet une lumière qui vient d'en haut.
fn anneau(p: &Painter, r: Rect, rayon: f32, couches: &[(f32, f32)], couleur: impl Fn(Vec2, usize) -> Color32) {
    const PAS: usize = 9;
    let k = rayon.min(r.width() / 2.0).min(r.height() / 2.0);
    let coins = [
        (pos2(r.right() - k, r.top() + k), -FRAC_PI_2),
        (pos2(r.right() - k, r.bottom() - k), 0.0),
        (pos2(r.left() + k, r.bottom() - k), FRAC_PI_2),
        (pos2(r.left() + k, r.top() + k), PI),
    ];
    let bord: Vec<(Pos2, Vec2)> =
        coins.iter().flat_map(|&(c, a)| (0..=PAS).map(move |i| (c, Vec2::angled(a + FRAC_PI_2 * i as f32 / PAS as f32)))).collect();
    let n = bord.len() as u32;
    let mut m = Mesh::default();
    for (i, &(d, dy)) in couches.iter().enumerate() {
        for &(c, v) in &bord {
            m.colored_vertex(c + v * (k + d).max(0.0) + vec2(0.0, dy), couleur(v, i));
        }
    }
    for i in 0..couches.len() as u32 - 1 {
        for j in 0..n {
            let (a, b) = (i * n + j, i * n + (j + 1) % n);
            m.add_triangle(a, b, a + n);
            m.add_triangle(b, a + n, b + n);
        }
    }
    p.add(m);
}

/// Ombre portée, seulement autour de la forme : ce qui est translucide n'est pas assombri
/// par en dessous.
fn ombre(p: &Painter, r: Rect, rayon: f32, flou: f32, bas: f32, force: f32) {
    const N: usize = 7;
    let couches: [(f32, f32); N] = std::array::from_fn(|i| {
        let t = i as f32 / (N - 1) as f32;
        (flou * t - 0.5, bas * t)
    });
    anneau(p, r, rayon, &couches, |v, i| {
        let t = i as f32 / (N - 1) as f32;
        let sens = 0.35 + 0.65 * ((v.y + 0.4) / 1.4).clamp(0.0, 1.0);
        Color32::from_black_alpha((255.0 * force * sens * (1.0 - t).powi(2)) as u8)
    });
}

/// Liseré de lumière au bord : blanc plus ou moins fort en haut, sur les côtés, en bas.
fn lisere(p: &Painter, r: Rect, rayon: f32, [haut, cote, bas]: [f32; 3]) {
    anneau(p, r, rayon, &[(0.1, 0.0), (-0.6, 0.0), (-1.2, 0.0), (-1.9, 0.0)], |v, i| {
        let k = if v.y < 0.0 { cote + (haut - cote) * -v.y } else { cote + (bas - cote) * v.y };
        blanc(if i == 0 || i == 3 { 0.0 } else { k } as u8)
    });
}

/// Lumière à une hauteur donnée d'un élément en relief : -1 tout en haut, 1 tout en bas.
fn modelage(y: f32, force: f32) -> Color32 {
    if y < 0.0 {
        blanc((EBLOUI * (-y).powf(1.6) * force) as u8)
    } else {
        Color32::from_black_alpha((NUIT * y.powf(1.4) * force) as u8)
    }
}

/// Une couleur posée sur une autre.
fn sur_fond(dessus: Color32, dessous: Color32) -> Color32 {
    let reste = 1.0 - dessus.a() as f32 / 255.0;
    let c = |a: u8, b: u8| (a as f32 + b as f32 * reste).round().min(255.0) as u8;
    Color32::from_rgba_premultiplied(c(dessus.r(), dessous.r()), c(dessus.g(), dessous.g()), c(dessus.b(), dessous.b()), c(dessus.a(), dessous.a()))
}

/// Pastille d'une seule pièce, du bord vers le milieu. `couleur` dépend de la hauteur, de -1
/// à 1. Un rectangle arrondi ordinaire superpose des triangles au milieu : translucide, il
/// y laisse un trait.
fn corps_rond(p: &Painter, r: Rect, couleur: impl Fn(f32) -> Color32) {
    let k = r.height().min(r.width()) / 2.0;
    let f = 0.5 / p.ctx().pixels_per_point();
    let couches = [f, -f, -0.22 * k, -0.45 * k, -0.7 * k, -k];
    anneau(p, r, k, &couches.map(|d| (d, 0.0)), |v, i| if i == 0 { Color32::TRANSPARENT } else { couleur(v.y * (k + couches[i]) / k) });
}

/// Pastille unie, sans relief.
pub fn pilule(p: &Painter, r: Rect, c: Color32) {
    if c.a() > 0 && r.is_positive() {
        corps_rond(p, r, |_| c);
    }
}

/// Matière commune à tout ce qui se clique : une ombre dessous, la couleur, la lumière d'en
/// haut, puis un bord clair en haut et sombre en bas, comme une tranche. Rien n'est en
/// creux. `haut` dit de combien l'élément ressort. Enfoncé, il descend d'un point, perd son
/// ombre et la lumière s'inverse. Renvoie la place où il est dessiné.
pub fn relief(p: &Painter, r: Rect, fond: Color32, haut: f32, presse: bool) -> Rect {
    // Une surface translucide accroche moins la lumière qu'une surface pleine.
    relief_doux(p, r, fond, haut, presse, 0.45 + 0.45 * fond.a() as f32 / 255.0)
}

/// Même matière, avec une lumière de force donnée.
fn relief_doux(p: &Painter, r: Rect, fond: Color32, haut: f32, presse: bool, force: f32) -> Rect {
    // Sur des points d'écran entiers, les bords droits restent nets.
    let r = if presse { r.translate(vec2(0.0, 1.0)) } else { r }.round_to_pixels(p.ctx().pixels_per_point());
    let rayon = r.height().min(r.width()) / 2.0;
    let plein = fond.a() as f32 / 255.0;
    if presse {
        corps_rond(p, r, |y| sur_fond(modelage(-y, 0.75 * force), fond));
        return r;
    }
    ombre(p, r, rayon, 2.6 * haut, haut, 0.24 + 0.20 * plein);
    corps_rond(p, r, |y| sur_fond(modelage(y, force), fond));
    anneau(p, r, rayon, &[(0.1, 0.0), (-0.6, 0.0), (-1.2, 0.0), (-1.9, 0.0)], |v, i| {
        let (clair, sombre) = (40.0 + 78.0 * -v.y, 58.0 * v.y - 6.0);
        match i {
            0 | 3 => Color32::TRANSPARENT,
            _ if v.y < 0.0 => blanc((clair * force) as u8),
            _ if sombre > 0.0 => Color32::from_black_alpha((sombre * force) as u8),
            _ => blanc(((40.0 - 380.0 * v.y).max(0.0) * force) as u8),
        }
    });
    r
}

/// Blanc de la bille d'un interrupteur. Un peu en dessous du blanc pur : la lumière se voit.
const IVOIRE: Color32 = Color32::from_rgb(0xEE, 0xF0, 0xF4);

/// Verre teinté d'un élément choisi : la couleur vive, en partie. Sur les cartes sombres du
/// thème transparent, 32 % suffisent. Sur une carte colorée il en faut plus, sinon l'élément
/// choisi serait plus sombre que les autres et paraîtrait en creux. Une couleur très claire
/// est dosée plus bas : le texte blanc garde un contraste de 5. Seule l'action principale a
/// la couleur pleine.
fn teinte(c: &Charte, h: f32) -> Color32 {
    dose(c, if c.glace.is_some() { 0.32 } else { 0.50 }, h)
}

fn dose(c: &Charte, mut k: f32, h: f32) -> Color32 {
    let fond = |k: f32| mix(Color32::from_rgb(0x1D, 0x1E, 0x22), c.accent, k);
    while k > 0.2 && lumiere(fond(k)) > 0.15 {
        k -= 0.02;
    }
    fond(k + 0.05 * h)
}

/// Icône posée sur le verre teinté.
pub fn sur_teinte(accent: Color32) -> Color32 {
    mix(accent, Color32::WHITE, 0.50)
}

/// Élément qu'on choisit ou non. `t` va de 0, du verre simple, à 1, du verre teinté avec un
/// bord fin de la couleur vive. `h` : survol.
fn choix(p: &Painter, r: Rect, [t, h]: [f32; 2], haut: f32, presse: bool) -> Rect {
    let ch = charte(p.ctx());
    let r = relief_doux(p, r, mix(mix(blanc(24), blanc(42), h), teinte(&ch, h), t), haut, presse, 0.49 + 0.09 * t);
    bord_vif(p, r, ch.accent, t);
    r
}

/// Bouton de l'action principale.
fn teinte_vive(p: &Painter, r: Rect, h: f32, presse: bool) -> Rect {
    let ch = charte(p.ctx());
    let r = relief_doux(p, r, dose(&ch, 0.62, h), 3.5, presse, 0.62);
    bord_vif(p, r, ch.accent, 1.0);
    r
}

/// Bord fin de la couleur vive.
fn bord_vif(p: &Painter, r: Rect, accent: Color32, t: f32) {
    if t > 0.0 {
        let bord = |y: f32| mix(accent, Color32::WHITE, 0.22 * (-y).max(0.0)).gamma_multiply((0.66 + 0.10 * -y) * t);
        anneau(p, r, r.height().min(r.width()) / 2.0, &[(0.1, 0.0), (-0.6, 0.0), (-1.2, 0.0), (-1.9, 0.0)], |v, i| if i == 0 || i == 3 { Color32::TRANSPARENT } else { bord(v.y) });
    }
}

/// Voile posé sur l'image du jeu : sombre à gauche, sous le texte, et rien à droite.
/// En courbe douce, pour qu'on ne voie pas où il s'arrête.
pub fn ombre_lecture() -> ColorImage {
    const W: usize = 256;
    const H: usize = 48;
    let doux = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let pixels = (0..W * H).map(|i| {
        let (u, v) = ((i % W) as f32 / (W - 1) as f32, (i / W) as f32 / (H - 1) as f32);
        let a = 1.0 - (1.0 - 0.88 * (1.0 - doux(0.22, 1.0, u))) * (1.0 - 0.30 * doux(0.45, 1.0, v) * (1.0 - u));
        Color32::from_rgba_premultiplied((10.0 * a) as u8, (11.0 * a) as u8, (14.0 * a) as u8, (255.0 * a) as u8)
    });
    ColorImage { size: [W, H], pixels: pixels.collect() }
}

/// Teinte du verre fumé.
const FUMEE: [f32; 3] = [13.0, 14.0, 18.0];
/// Blanc ajouté par-dessus la fumée : la carte se détache même d'un fond noir.
const VOILE: f32 = 14.0 / 255.0;
/// Voile noir sur toute la fenêtre, sous les cartes.
pub const TEINTE: f32 = 0.08;
/// Lumière en haut d'une carte, et sa hauteur.
const REFLET: f32 = 0.31;
fn reflet(h: f32) -> f32 {
    (h * 0.6).min(90.0)
}

/// Panneau d'une carte. À travers la fenêtre, une vraie vitre fumée ; sinon, la matière
/// du fond du jeu, encore plus floue. Coût quasi nul.
pub fn verre(p: &Painter, ctx: &Context, r: Rect, rayon: u8) {
    let Some(defaut) = charte(ctx).glace else { return plein(p, ctx, r, rayon) };
    // Chaque vitre fonce selon ce qu'elle a derrière elle, pas plus.
    let (n, cible) = ctx.data_mut(|d| {
        let n = d.get_temp_mut_or_default::<Vitres>(Id::new("vitres")).len();
        (n, d.get_temp::<Arc<Vec<f32>>>(Id::new("fumées")).and_then(|f| f.get(n).copied()).unwrap_or(defaut))
    });
    let a = ctx.animate_value_with_time(Id::new(("fumée", n)), cible, 0.5);
    let k = rayon as f32;
    ombre(p, r, k, 20.0, 6.0, 0.34);
    let c = FUMEE.map(|v| (v * a) as u8);
    remplir(p, r, rayon, Color32::from_rgba_premultiplied(c[0], c[1], c[2], (255.0 * a) as u8));
    vernis(p, ctx, r, rayon);
    let vitre = Vitre { cadre: r, vue: r.intersect(p.clip_rect()), fumee: a };
    ctx.data_mut(|d| Arc::make_mut(d.get_temp_mut_or_default::<Vitres>(Id::new("vitres"))).push(vitre));
}

/// Fond translucide aux coins ronds. Quand les coins font toute la hauteur, un rectangle
/// arrondi ordinaire laisse un trait au milieu : c'est alors une pastille.
fn remplir(p: &Painter, r: Rect, rayon: u8, c: Color32) {
    if 2.0 * rayon as f32 > r.height() - 1.0 {
        pilule(p, r, c);
    } else {
        p.rect_filled(r, CornerRadius::same(rayon), c);
    }
}

/// Ce qui fait le verre, par-dessus sa fumée : un voile clair, la lumière du haut, et un bord
/// qui l'attrape, plus en haut qu'en bas.
fn vernis(p: &Painter, ctx: &Context, r: Rect, rayon: u8) {
    remplir(p, r, rayon, blanc((255.0 * VOILE) as u8));
    let haut = Rect::from_min_max(r.min, pos2(r.right(), r.top() + reflet(r.height())));
    let coins = CornerRadius { nw: rayon, ne: rayon, sw: 0, se: 0 };
    p.add(epaint::RectShape::filled(haut, coins, Color32::WHITE.gamma_multiply(REFLET)).with_texture(charte(ctx).modele, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))));
    lisere(p, r, rayon as f32, [150.0, 62.0, 40.0]);
}

/// Fumée qu'il faut devant une clarté donnée (0 à 255) pour qu'un texte se lise, jamais
/// plus : devant un fond sombre le verre reste clair, devant une page blanche il fonce.
pub fn fumee_pour(clarte: f32, mini: f32) -> f32 {
    /// Clarté à ne pas dépasser sous un texte blanc.
    const LISIBLE: f32 = 72.0;
    let cible = (LISIBLE - 255.0 * VOILE) / (1.0 - VOILE);
    let b = clarte * (1.0 - TEINTE);
    ((b - cible) / (b - FUMEE[1]).max(1.0)).clamp(mini, 0.90)
}

/// Le contraire de `verre` : la clarté qu'il y avait derrière, d'après celle qu'on lit à
/// l'écran, à `y` du haut d'une vitre haute de `h`.
pub fn derriere(lu: f32, fumee: f32, y: f32, h: f32) -> f32 {
    let lumiere = REFLET * EBLOUI / 255.0 * (1.0 - y / reflet(h)).max(0.0).powf(1.6);
    let sous = |v: f32, blanc: f32| (v - 255.0 * blanc) / (1.0 - blanc);
    let v = sous(sous(lu, lumiere), VOILE) - FUMEE[1] * fumee;
    (v / (1.0 - fumee) / (1.0 - TEINTE)).clamp(0.0, 255.0)
}

/// Panneau opaque : le fond du jeu redessiné, encore plus flou, un voile et un liseré.
pub fn plein(p: &Painter, ctx: &Context, r: Rect, rayon: u8) {
    let c = charte(ctx);
    let e = c.ecran;
    let uv = Rect::from_min_max(
        pos2((r.left() - e.left()) / e.width(), (r.top() - e.top()) / e.height()),
        pos2((r.right() - e.left()) / e.width(), (r.bottom() - e.top()) / e.height()),
    );
    let cr = CornerRadius::same(rayon);
    ombre(p, r, rayon as f32, 20.0, 6.0, 0.30);
    p.add(epaint::RectShape::filled(r, cr, Color32::WHITE).with_texture(c.givre, uv));
    p.rect(r, cr, blanc(13), Stroke::new(1.0_f32, blanc(32)), StrokeKind::Inside);
}

/// Marges d'une carte : sur les côtés et en bas, puis au-dessus de la ligne de titre.
pub const MARGE: f32 = 16.0;
pub const HAUT: f32 = 10.0;

/// Carte à une place précise. Elle ne réagit pas à la souris.
pub fn carte<R>(ui: &mut Ui, r: Rect, contenu: impl FnOnce(&mut Ui) -> R) -> R {
    poser_carte(ui, r, R_CARTE, contenu)
}

fn poser_carte<R>(ui: &mut Ui, r: Rect, rayon: u8, contenu: impl FnOnce(&mut Ui) -> R) -> R {
    verre(ui.painter(), ui.ctx(), r, rayon);
    let dedans = Rect::from_min_max(r.min + vec2(MARGE, HAUT), r.max - Vec2::splat(MARGE));
    let mut c = ui.new_child(UiBuilder::new().max_rect(dedans).layout(Layout::top_down(Align::Min)));
    c.set_clip_rect(c.clip_rect().intersect(r));
    contenu(&mut c)
}

/// Fenêtre posée sur la page. À travers le thème transparent, un verre dépoli : la page se
/// devine dessous, floue et assombrie, sans gêner la lecture. Sinon, un panneau plein.
pub fn fenetre<R>(ui: &mut Ui, r: Rect, contenu: impl FnOnce(&mut Ui) -> R) -> R {
    panneau(ui, r, R_CARTE, 0.32);
    let mut c = ui.new_child(UiBuilder::new().max_rect(r.shrink(24.0)).layout(Layout::top_down(Align::Min)));
    c.set_clip_rect(c.clip_rect().intersect(r));
    contenu(&mut c)
}

/// Le fond d'une fenêtre. `fumee` : ce que le verre assombrit de lui-même.
fn panneau(ui: &Ui, r: Rect, rayon: u8, fumee: f32) {
    let p = ui.painter();
    if charte(ui.ctx()).glace.is_some() && crate::flou::possible() {
        ombre(p, r, rayon as f32, 28.0, 10.0, 0.46);
        crate::flou::vitre(p, r, rayon as f32, p.opacity());
        let c = FUMEE.map(|v| (v * fumee) as u8);
        p.rect_filled(r, CornerRadius::same(rayon), Color32::from_rgba_premultiplied(c[0], c[1], c[2], (255.0 * fumee) as u8));
        vernis(p, ui.ctx(), r, rayon);
    } else {
        plein(p, ui.ctx(), r, rayon);
    }
}

/// Menu du clic droit, à l'endroit cliqué. Renvoie la ligne choisie ; `Some(None)` : fermé
/// sans rien choisir.
pub fn menu(ctx: &Context, ou: Pos2, lignes: &[(&str, &str)]) -> Option<Option<usize>> {
    const LARGE: f32 = 172.0;
    const LIGNE: f32 = 36.0;
    const BORD: f32 = 6.0;
    let ecran = ctx.screen_rect();
    let taille = vec2(LARGE, 2.0 * BORD + LIGNE * lignes.len() as f32);
    // Près d'un bord, il s'ouvre de l'autre côté de la souris.
    let coin = |v: f32, t: f32, fin: f32| if v + t > fin - 8.0 { (v - t).max(8.0) } else { v };
    let r = Rect::from_min_size(pos2(coin(ou.x, taille.x, ecran.right()), coin(ou.y, taille.y, ecran.bottom())), taille);
    let mut out = ctx.input(|i| i.key_pressed(Key::Escape) || !i.focused).then_some(None);
    Area::new(Id::new("menu")).order(Order::Foreground).fixed_pos(Pos2::ZERO).show(ctx, |ui| {
        let dehors = ui.allocate_rect(ecran, Sense::click());
        if (dehors.clicked() || dehors.secondary_clicked()) && !dehors.interact_pointer_pos().is_some_and(|p| r.contains(p)) {
            out = Some(None);
        }
        panneau(ui, r, 14, 0.62);
        for (i, (signe, nom)) in lignes.iter().enumerate() {
            let l = Rect::from_min_size(r.min + vec2(BORD, BORD + LIGNE * i as f32), vec2(LARGE - 2.0 * BORD, LIGNE)).shrink2(vec2(0.0, 1.0));
            let x = ui.interact(l, Id::new(("menu", i)), Sense::click());
            let h = survol(ui, &x);
            let p = ui.painter();
            if h > 0.01 {
                relief(p, l, blanc((38.0 * h) as u8), 2.0 * h, x.is_pointer_button_down_on());
            }
            icone(p, l.left() + 12.0, l.center().y, signe, 16.0, BLANC);
            p.text(pos2(l.left() + 38.0, l.center().y), Align2::LEFT_CENTER, *nom, moyen(TEXTE), BLANC);
            focus(ui, &x, 17);
            x.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, *nom));
            if main_sur(x, true).clicked() {
                sound::play(Sound::Click);
                out = Some(Some(i));
            }
        }
    });
    out
}

/// Pose une icône à gauche de `x`, centrée sur `y`. On centre le dessin et non sa
/// ligne de texte : les arrondis de la police changent avec la taille de la fenêtre.
pub fn icone(p: &Painter, x: f32, y: f32, ico: &str, taille: f32, c: Color32) {
    let g = p.layout_no_wrap(ico.into(), picto(taille), c);
    p.galley(pos2(x, y - g.mesh_bounds.center().y), g, c);
}

/// La même, dans une ligne : elle prend sa place comme un mot.
pub fn symbole(ui: &mut Ui, ico: &str, taille: f32, c: Color32) {
    let z = ui.painter().layout_no_wrap(ico.into(), picto(taille), c).size();
    let (r, _) = ui.allocate_exact_size(z, Sense::hover());
    icone(ui.painter(), r.left(), r.center().y, ico, taille, c);
}

/// Écrit un mot centré sur `y` par la hauteur de ses capitales.
fn mot(p: &Painter, x: f32, y: f32, g: std::sync::Arc<Galley>, f: FontId, c: Color32) {
    let milieu = p.layout_no_wrap("H".into(), f, c).mesh_bounds.center().y;
    p.galley_with_override_text_color(pos2(x, y - milieu), g, c);
}

pub fn texte(ui: &mut Ui, s: &str, f: FontId, c: Color32) -> Response {
    ui.add(Label::new(RichText::new(s).font(f).color(c)).wrap())
}

/// Une ligne, coupée si elle dépasse. La phrase entière vient alors au survol.
pub fn texte_court(ui: &mut Ui, s: &str, f: FontId, c: Color32) {
    ui.add(Label::new(RichText::new(s).font(f).color(c)).truncate());
}

/// Trois épaisseurs, pas une de plus. La ligne de titre et les boutons.
pub const BOUTON_H: f32 = 34.0;
/// Ce qui se règle dans une carte, et ce qui est plus discret : listes, choix, barres à régler,
/// pastilles, petit bouton au bout d'une ligne.
pub const MENU_H: f32 = 28.0;
/// Largeur d'une liste ou d'une barre à régler.
pub const LISTE_L: f32 = 206.0;
pub const LISTE: Vec2 = vec2(LISTE_L, MENU_H);
/// L'action de la page, et la barre des onglets.
pub const GRAND_H: f32 = 44.0;

/// Hauteur de la ligne de titre. La même partout : d'une carte à l'autre, les titres sont
/// alignés, et les boutons à droite aussi.
pub const TITRE_H: f32 = BOUTON_H;

/// Le titre seul. Une icône devant chaque titre n'apprend rien et charge la page.
pub fn titre_carte(ui: &mut Ui, s: &str) {
    entete(ui, s, |_| ());
}

/// Écarts d'une carte de réglages, les mêmes partout : l'œil voit toujours une vingtaine de
/// points entre deux réglages, qu'ils soient des interrupteurs, des listes ou des barres.
pub const ENTRE: f32 = 20.0;
/// Ligne d'un interrupteur, et le vide au-dessus et au-dessous de sa piste.
pub const LIGNE_H: f32 = 40.0;
const VIDE: f32 = (LIGNE_H - 22.0) / 2.0;
/// Nom d'un réglage, puis l'écart jusqu'à ce qui le règle.
const NOM_H: f32 = 20.0;
const NOM_BAS: f32 = 8.0;
/// Deux réglages l'un sous l'autre, du haut du premier au bas du second, sans le premier nom.
pub const DEUX_H: f32 = 2.0 * MENU_H + ENTRE + NOM_H + NOM_BAS;

/// Titre d'une carte de réglages. Dessous, plus aucun écart automatique : voir `nommer`,
/// `ENTRE` et `vide`.
pub fn entete_reglages<R>(ui: &mut Ui, s: &str, droite: impl FnOnce(&mut Ui) -> R) -> R {
    ui.spacing_mut().item_spacing.y = 0.0;
    let r = entete(ui, s, droite);
    ui.add_space(ENTRE - VIDE);
    r
}

/// Le vide d'un interrupteur : à ajouter quand autre chose le remplace, ou à retirer d'un écart.
pub fn vide(ui: &mut Ui) {
    ui.add_space(VIDE);
}

/// Entre une ligne d'interrupteur et un réglage qui a un nom.
pub fn ecart_sous_ligne(ui: &mut Ui) {
    ui.add_space(ENTRE - VIDE);
}

/// Nom d'un réglage, posé au-dessus de lui.
pub fn nommer(ui: &mut Ui, s: &str) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let g = ui.painter().layout_no_wrap(s.into(), moyen(TEXTE), BLANC);
    let (r, _) = ui.allocate_exact_size(vec2(g.size().x, NOM_H), Sense::hover());
    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, BLANC);
    ui.add_space(NOM_BAS);
}

/// Ligne de titre avec un élément à droite : le titre se raccourcit au besoin.
pub fn entete<R>(ui: &mut Ui, s: &str, droite: impl FnOnce(&mut Ui) -> R) -> R {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), TITRE_H), Sense::hover());
    // Un bouton arrondi va un peu plus près du bord que le texte : à l'œil, ils s'alignent.
    let large = Rect::from_min_max(r.min, pos2(r.right() + 4.0, r.bottom()));
    let mut d = ui.new_child(UiBuilder::new().max_rect(large).layout(Layout::right_to_left(Align::Center)));
    let out = droite(&mut d);
    let fin = if d.min_rect().width() > 1.0 { d.min_rect().left() - 12.0 } else { r.right() };
    let g = Rect::from_min_max(r.min, pos2(fin.max(r.left() + 60.0), r.bottom()));
    let mut a = ui.new_child(UiBuilder::new().max_rect(g).layout(Layout::left_to_right(Align::Center)));
    a.add(Label::new(RichText::new(s).font(fort(SECTION)).color(BLANC)).truncate());
    out
}

/// Animation seulement au premier plan : l'appli doit rester légère.
pub fn duree(ctx: &Context, t: f32) -> f32 {
    if ctx.input(|i| i.focused) { t } else { 0.0 }
}

/// Fondu court à l'ouverture d'une page. Rien ne glisse.
pub fn fondu(ctx: &Context, depuis: f64) -> f32 {
    let t = ((ctx.input(|i| i.time) - depuis) as f32 / 0.14).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    t
}

// ───────────────────────── Boutons ─────────────────────────

fn survol(ui: &Ui, r: &Response) -> f32 {
    ui.ctx().animate_bool_with_time(r.id.with("survol"), r.hovered() || r.has_focus(), 0.12)
}

fn focus(ui: &Ui, r: &Response, rayon: u8) {
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.expand(2.5), CornerRadius::same(rayon.saturating_add(2)), Stroke::new(1.5_f32, BLANC), StrokeKind::Outside);
    }
}

fn main_sur(r: Response, actif: bool) -> Response {
    if actif { r.on_hover_cursor(CursorIcon::PointingHand) } else { r }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Genre {
    Plein,
    Verre,
    /// Posé sur l'image du jeu : ardoise, assez foncé devant un ciel clair, assez clair
    /// devant une ombre, avec un liseré tout autour. En bas aussi : sinon, sur une image
    /// sombre, on ne voit pas où il s'arrête.
    Fume,
}

const ARDOISE: Color32 = Color32::from_rgba_premultiplied(44, 46, 52, 190);
const ARDOISE_VIVE: Color32 = Color32::from_rgba_premultiplied(60, 62, 69, 204);
const LISERE_FUME: [f32; 3] = [0.0, 48.0, 86.0];

/// Bouton arrondi avec icône facultative, en léger relief : la lumière vient d'en haut.
/// Au survol il s'éclaire un peu ; au clic il s'enfonce d'un pixel et perd son ombre.
pub fn bouton(ui: &mut Ui, ico: &str, libelle: &str, genre: Genre, haut: f32, actif: bool) -> Response {
    let taille = if haut < BOUTON_H { PETIT } else if haut > BOUTON_H { SECTION } else { TEXTE };
    let g = ui.painter().layout_no_wrap(libelle.into(), fort(taille), Color32::PLACEHOLDER);
    let gi = (!ico.is_empty()).then(|| ui.painter().layout_no_wrap(ico.into(), picto(taille + 2.0), Color32::PLACEHOLDER));
    let gap = if libelle.is_empty() || gi.is_none() { 0.0 } else { 8.0 };
    let w_ico = gi.as_ref().map_or(0.0, |x| x.size().x);
    let interieur = g.size().x + gap + w_ico;
    let w = if libelle.is_empty() { haut } else { interieur + haut * 0.8 };
    let (rect, r) = ui.allocate_exact_size(vec2(w, haut), if actif { Sense::click() } else { Sense::hover() });
    let h = if actif { survol(ui, &r) } else { 0.0 };
    let presse = actif && r.is_pointer_button_down_on();
    let k = haut / 2.0;
    let accent = charte(ui.ctx()).accent;
    let p = ui.painter();
    let (fond, c) = match genre {
        Genre::Plein if actif => (blanc(0), BLANC),
        Genre::Fume => (mix(ARDOISE, ARDOISE_VIVE, h), if actif { BLANC } else { blanc(186) }),
        _ => (mix(blanc(24), blanc(42), h), if actif { BLANC } else { discret() }),
    };
    let rc = match genre {
        // L'action principale : le verre teinté d'un élément choisi, plus soutenu. En couleur
        // pleine, elle écrasait le reste de la page.
        Genre::Plein if actif => teinte_vive(p, rect, h, presse),
        _ if actif => relief(p, rect, fond, 3.5, presse),
        _ => plat(p, rect, fond),
    };
    if genre == Genre::Fume {
        lisere(p, rc, k, LISERE_FUME);
    }
    let mut x = rc.center().x - interieur / 2.0;
    if gi.is_some() {
        icone(p, x, rc.center().y, ico, taille + 2.0, if genre == Genre::Plein && actif { sur_teinte(accent) } else { c });
        x += w_ico + gap;
    }
    mot(p, x, rc.center().y, g, fort(taille), c);
    focus(ui, &r, k as u8);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, actif, libelle));
    if r.clicked() {
        sound::play(Sound::Click);
    }
    main_sur(r, actif)
}

/// Ce qui ne se clique pas en ce moment : la même forme, sans relief.
fn plat(p: &Painter, r: Rect, fond: Color32) -> Rect {
    let r = r.round_to_pixels(p.ctx().pixels_per_point());
    pilule(p, r, fond);
    lisere(p, r, r.height() / 2.0, [26.0, 26.0, 26.0]);
    r
}

/// Bouton rond avec une seule icône et une bulle d'aide.
pub fn rond(ui: &mut Ui, ico: &str, aide: &str, genre: Genre) -> Response {
    let r = bouton(ui, ico, "", genre, 34.0, true);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, aide));
    bulle(r, aide)
}

/// Marge entre un élément et la barre dessinée qui le porte, en points d'écran entiers : la
/// même dessus et dessous. Sinon chacun s'arrondit de son côté, et l'œil voit la différence.
fn marge(ctx: &Context, m: f32) -> f32 {
    let point = ctx.pixels_per_point();
    (m * point).round() / point
}

/// Choix en segments. Renvoie l'indice cliqué.
pub fn segments(ui: &mut Ui, id: &str, choix: &[(&str, String)], actuel: usize, haut: f32) -> Option<usize> {
    let gal: Vec<_> = choix
        .iter()
        .map(|(i, c)| {
            (
                (!i.is_empty()).then(|| ui.painter().layout_no_wrap(i.to_string(), picto(16.0), Color32::PLACEHOLDER)),
                ui.painter().layout_no_wrap(c.clone(), fort(TEXTE), Color32::PLACEHOLDER),
            )
        })
        .collect();
    // Une icône seule n'a pas d'espace après elle.
    let large = |(i, g): &(Option<Arc<Galley>>, Arc<Galley>)| match i {
        Some(i) if g.size().x < 1.0 => i.size().x,
        Some(i) => i.size().x + 7.0 + g.size().x,
        None => g.size().x,
    };
    let larg: Vec<f32> = gal.iter().map(|x| large(x) + 30.0).collect();
    let (rect, _) = ui.allocate_exact_size(vec2(larg.iter().sum::<f32>() + 8.0, haut), Sense::hover());
    // Une barre de verre en relief, sur laquelle glisse le choix, un cran plus haut. Tout se
    // place d'après la barre dessinée, posée sur des points d'écran entiers : la marge est
    // alors la même dessus et dessous, quelle que soit la taille de la fenêtre.
    let rect = relief(ui.painter(), rect, blanc(24), 3.0, false);
    let marge = marge(ui.ctx(), 4.0);
    let mut xs = vec![rect.left() + marge];
    larg.iter().for_each(|w| xs.push(xs.last().unwrap() + w));
    let a = actuel.min(choix.len() - 1);
    let k = ui.id().with(id);
    let x0 = ui.ctx().animate_value_with_time(k.with("x"), xs[a] - rect.left(), 0.18) + rect.left();
    let w0 = ui.ctx().animate_value_with_time(k.with("w"), larg[a], 0.18);
    let ph = rect.height() - 2.0 * marge;
    let choisi = Rect::from_min_size(pos2(x0, rect.top() + marge), vec2(w0, ph));
    let accent = charte(ui.ctx()).accent;
    self::choix(ui.painter(), choisi, [1.0, 0.0], 2.5, false);
    let mut out = None;
    for (i, (gi, g)) in gal.into_iter().enumerate() {
        let cell = Rect::from_min_size(pos2(xs[i], rect.top() + marge), vec2(larg[i], ph));
        let r = ui.interact(cell, k.with(i), Sense::click());
        let sel = ui.ctx().animate_bool_with_time(k.with(("s", i)), i == a, 0.16);
        let h = survol(ui, &r);
        pilule(ui.painter(), cell, blanc((20.0 * h * (1.0 - sel)) as u8));
        let c = mix(mix(pose(), BLANC, h), BLANC, sel);
        let mut x = cell.center().x - (larg[i] - 30.0) / 2.0;
        if let Some(gi) = gi {
            icone(ui.painter(), x, cell.center().y, choix[i].0, 16.0, mix(c, sur_teinte(accent), sel));
            x += gi.size().x + 7.0;
        }
        mot(ui.painter(), x, cell.center().y, g, fort(TEXTE), c);
        focus(ui, &r, (ph / 2.0) as u8);
        r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, i == a, &choix[i].1));
        if main_sur(r, true).clicked() && i != a {
            sound::play(Sound::Click);
            out = Some(i);
        }
    }
    out
}

/// Aide au survol, pour ce qui se passe d'explication à l'écran.
pub fn bulle(r: Response, s: &str) -> Response {
    if s.is_empty() { r } else { r.on_hover_text(RichText::new(s).font(moyen(PETIT))) }
}

/// Une ligne à interrupteur. Seul le titre s'affiche ; le reste ne vient que s'il sert.
#[derive(Clone, Copy, Default)]
pub struct Ligne<'a> {
    pub titre: &'a str,
    /// Explication, au survol.
    pub aide: &'a str,
    /// Sous le titre : ce qu'il faut savoir avant de cliquer.
    pub note: &'a str,
    /// Grisée : ne peut pas servir ici. `note` dit pourquoi.
    pub hors: bool,
}

/// Interrupteur sur toute la largeur. Vrai s'il vient d'être changé.
pub fn interrupteur(ui: &mut Ui, on: &mut bool, l: Ligne) -> bool {
    let actif = !l.hors;
    let deux = !l.note.is_empty();
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), if deux { 50.0 } else { LIGNE_H }), if actif { Sense::click() } else { Sense::hover() });
    let vu = *on && actif;
    let t = ui.ctx().animate_bool_with_time(r.id.with("on"), vu, 0.18);
    let accent = charte(ui.ctx()).accent;
    let p = ui.painter();
    let piste = Rect::from_min_size(pos2(rect.left(), rect.center().y - 11.0), vec2(40.0, 22.0));
    let m = marge(ui.ctx(), 2.0);
    let bille = |b: Rect| Rect::from_min_size(b.min + vec2(m + (b.width() - b.height()) * t, m), Vec2::splat(b.height() - 2.0 * m));
    if actif {
        let h = survol(ui, &r);
        let b = relief(p, piste, mix(mix(blanc(36), blanc(52), h), mix(accent, Color32::WHITE, h * 0.10), t), 2.5, false);
        relief(p, bille(b), IVOIRE, 2.0, false);
    } else {
        let b = plat(p, piste, blanc(16));
        pilule(p, bille(b).shrink(1.0), blanc(96));
    }
    let x = piste.right() + 14.0;
    let large = rect.right() - x;
    let ligne = |s: &str, f: FontId, dy: f32, c: Color32| {
        let mut job = text::LayoutJob::simple_singleline(s.into(), f, c);
        job.wrap = text::TextWrapping::truncate_at_width(large);
        let g = p.layout_job(job);
        p.galley(pos2(x, rect.center().y + dy - g.size().y / 2.0), g, c);
    };
    ligne(l.titre, moyen(TEXTE), if deux { -10.0 } else { 0.0 }, if actif { BLANC } else { discret() });
    if deux {
        ligne(l.note, corps(PETIT), 10.0, discret());
    }
    focus(ui, &r, 11);
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, actif, vu, l.titre));
    let mut r = main_sur(r, actif);
    if !l.aide.is_empty() {
        // Près du curseur : sous la ligne, la bulle cacherait l'interrupteur suivant.
        r = r.on_hover_text_at_pointer(RichText::new(l.aide).font(moyen(PETIT)));
    }
    let clic = r.clicked() && actif;
    if clic {
        *on = !*on;
        sound::play(Sound::Toggle);
    }
    clic
}

/// Les trois boutons d'une fenêtre, dans la même matière que les onglets. Renvoie celui qui
/// est cliqué : 0 réduire, 1 agrandir, 2 fermer.
pub fn boutons_fenetre(ui: &mut Ui, agrandie: bool) -> Option<usize> {
    use crate::ico;
    use crate::langue::mot;
    const L: f32 = 36.0;
    const H: f32 = BOUTON_H;
    let (r, _) = ui.allocate_exact_size(vec2(3.0 * L + 6.0, H), Sense::hover());
    let b = relief(ui.painter(), r, blanc(24), 3.0, false);
    let mut out = None;
    let agrandir = if agrandie { (ico::COPY, mot("Reprendre sa taille", "Restore")) } else { (ico::SQUARE, mot("Agrandir", "Maximize")) };
    for (i, (signe, nom)) in [(ico::MINUS, mot("Réduire", "Minimize")), agrandir, (ico::X, mot("Fermer", "Close"))].into_iter().enumerate() {
        let m = marge(ui.ctx(), 3.0);
        let c = Rect::from_min_size(pos2(b.left() + 3.0 + L * i as f32, b.top() + m), vec2(L, b.height() - 2.0 * m));
        let x = ui.interact(c, ui.id().with(("fenêtre", i)), Sense::click());
        let h = survol(ui, &x);
        let p = ui.painter();
        // Fermer vire au rouge, comme partout dans Windows.
        pilule(p, c, if i == 2 { Color32::from_rgb(0xE5, 0x48, 0x4D).gamma_multiply(h) } else { blanc((34.0 * h) as u8) });
        let t = if i == 1 { 13.0 } else { 16.0 };
        let g = p.layout_no_wrap(signe.into(), picto(t), BLANC);
        icone(p, c.center().x - g.size().x / 2.0, c.center().y, signe, t, mix(pose(), BLANC, h));
        focus(ui, &x, 14);
        x.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, nom));
        if main_sur(x, true).clicked() {
            out = Some(i);
        }
    }
    out
}

/// Choix qu'on garde ou non, dans une série : verre teinté avec une coche s'il est gardé.
pub fn etiquette(ui: &mut Ui, nom: &str, precision: &str, on: bool) -> bool {
    const H: f32 = BOUTON_H;
    let g = ui.painter().layout_no_wrap(nom.into(), fort(TEXTE), Color32::PLACEHOLDER);
    let d = ui.painter().layout_no_wrap(precision.into(), corps(TEXTE), Color32::PLACEHOLDER);
    let plus = if precision.is_empty() { 0.0 } else { d.size().x + 7.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + plus + 46.0, H), Sense::hover());
    let r = ui.interact(rect, ui.id().with(("étiquette", nom)), Sense::click());
    let h = survol(ui, &r);
    let t = ui.ctx().animate_bool_with_time(r.id.with("on"), on, 0.18);
    let p = ui.painter();
    let accent = charte(ui.ctx()).accent;
    let b = choix(p, rect, [t, h], 2.5, r.is_pointer_button_down_on());
    icone(p, b.left() + 12.0, b.center().y, if on { crate::ico::CHECK } else { crate::ico::PLUS }, 14.0, mix(BLANC, sur_teinte(accent), t));
    let x = b.left() + 32.0;
    let l = g.size().x;
    mot(p, x, b.center().y, g, fort(TEXTE), BLANC);
    mot(p, x + l + 7.0, b.center().y, d, corps(TEXTE), pose());
    focus(ui, &r, 16);
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, nom));
    let clic = main_sur(r, true).clicked();
    if clic {
        sound::play(Sound::Toggle);
    }
    clic
}

/// Coin de l'écran à choisir : un petit écran et une place par coin. Un clic n'importe où
/// dans un quart choisit le sien. `noms` : en haut à gauche, en haut à droite, puis en bas.
pub fn coins(ui: &mut Ui, actuel: usize, noms: [&str; 4]) -> Option<usize> {
    // Aussi haut que deux réglages : son bas et le leur sont sur la même ligne.
    const ECRAN: Vec2 = vec2(LISTE_L, DEUX_H);
    const PLACE: Vec2 = vec2(58.0, 19.0);
    const BORD: f32 = 11.0;
    let (e, _) = ui.allocate_exact_size(ECRAN, Sense::hover());
    // L'écran est plat : seules ses places se cliquent, elles seules ressortent.
    ui.painter().rect(e, CornerRadius::same(14), Color32::from_black_alpha(66), Stroke::new(1.0_f32, blanc(44)), StrokeKind::Inside);
    let mut out = None;
    for (i, nom) in noms.into_iter().enumerate() {
        let (d, b) = ((i % 2) as f32, (i / 2) as f32);
        let quart = Rect::from_min_size(e.min + vec2(d, b) * ECRAN / 2.0, ECRAN / 2.0);
        let r = ui.interact(quart, ui.id().with(("coin", i)), Sense::click());
        let t = ui.ctx().animate_bool_with_time(r.id.with("on"), i == actuel, 0.18);
        let h = survol(ui, &r);
        let libre = ECRAN - PLACE - Vec2::splat(2.0 * BORD);
        let place = Rect::from_min_size(e.min + Vec2::splat(BORD) + vec2(d, b) * libre, PLACE);
        let p = ui.painter();
        let c = choix(p, place, [t, h], 2.0, r.is_pointer_button_down_on());
        // Choisie, la place devient un petit overlay : trois mesures côte à côte.
        for k in -1..=1 {
            let trait_ = Rect::from_center_size(c.center() + vec2(14.0 * k as f32, 0.0), vec2(9.0, 3.5));
            p.rect_filled(trait_, CornerRadius::same(1), BLANC.gamma_multiply(t));
        }
        focus(ui, &r, 14);
        r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, i == actuel, nom));
        if main_sur(r, true).clicked() && i != actuel {
            sound::play(Sound::Click);
            out = Some(i);
        }
    }
    out
}

/// Pourcentage à régler en glissant : une barre de verre qui se remplit, et sa prise au bout.
/// Un clic sur la barre y va tout droit, les flèches avancent d'un pas. Le nombre reste fixe.
pub fn glissiere(ui: &mut Ui, nom: &str, valeur: u32, bornes: std::ops::RangeInclusive<u32>, pas: u32) -> Option<u32> {
    const BARRE: Vec2 = vec2(LISTE_L, MENU_H);
    /// Longueur de la partie remplie, tout à gauche.
    const DEBUT: f32 = 22.0;
    /// De la prise au bout de la partie remplie.
    const PRISE: f32 = 9.0;
    /// Du nombre au bout de la barre.
    const NOMBRE: f32 = 20.0;
    let (min, max) = (*bornes.start(), *bornes.end());
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width().min(BARRE.x), BARRE.y), Sense::click_and_drag());
    let barre = relief(ui.painter(), Rect::from_center_size(rect.center(), vec2(rect.width(), BARRE.y)), blanc(24), 2.5, false);
    let m = marge(ui.ctx(), 3.0);
    let course = barre.width() - 2.0 * m - DEBUT;
    let mut v = valeur;
    if let Some(souris) = r.interact_pointer_pos() {
        // La prise reste sous le curseur.
        let t = ((souris.x - barre.left() - m - DEBUT + PRISE) / course).clamp(0.0, 1.0);
        v = min + ((max - min) as f32 * t / pas as f32).round() as u32 * pas;
    }
    if r.has_focus() {
        // Sans cela, les flèches passeraient au bouton d'à côté.
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, EventFilter { horizontal_arrows: true, ..Default::default() }));
        let (moins, plus) = ui.input(|i| (i.num_presses(Key::ArrowLeft) as u32, i.num_presses(Key::ArrowRight) as u32));
        v = (v + plus * pas).saturating_sub(moins * pas);
    }
    let v = v.clamp(min, max);
    let h = survol(ui, &r);
    let large = DEBUT + course * (v - min) as f32 / (max - min) as f32;
    let p = ui.painter();
    let plein = choix(p, Rect::from_min_size(barre.min + Vec2::splat(m), vec2(large, barre.height() - 2.0 * m)), [1.0, h], 2.0, r.is_pointer_button_down_on());
    // Chaque signe a sa case : le nombre ne bouge pas d'un point quand il change.
    let large = |c: char| p.layout_no_wrap(c.to_string(), fort(PETIT), BLANC).size().x;
    let case = "0123456789".chars().map(large).fold(0.0, f32::max);
    let mut x = barre.right() - NOMBRE;
    for (i, c) in format!("{v}\u{a0}%").char_indices().rev() {
        let l = if i > 0 && c.is_ascii_digit() { case } else { large(c) };
        p.text(pos2(x - l / 2.0, barre.center().y), Align2::CENTER_CENTER, c, fort(PETIT), BLANC);
        x -= l;
    }
    // La prise s'efface en passant derrière le nombre.
    let prise = pos2(plein.right() - PRISE, plein.center().y);
    let vue = ((x - prise.x).max(prise.x - barre.right() + NOMBRE) / 6.0 - 0.5).clamp(0.0, 1.0);
    p.rect_filled(Rect::from_center_size(prise, vec2(3.0, 12.0)), CornerRadius::same(2), IVOIRE.gamma_multiply(vue));
    focus(ui, &r, 15);
    r.widget_info(|| WidgetInfo::slider(true, v as f64, nom));
    let r = main_sur(r, true);
    if r.clicked() || r.drag_stopped() {
        sound::play(Sound::Click);
    }
    (v != valeur).then_some(v)
}

/// Une liste est-elle ouverte ? Échap la ferme alors, elle, et pas la fenêtre dessous.
pub fn liste_ouverte(ctx: &Context) -> bool {
    let vue = ctx.data(|d| d.get_temp::<u64>(Id::new("liste ouverte")));
    vue.is_some_and(|n| n + 1 >= ctx.cumulative_pass_nr())
}

/// Combien de lignes d'une liste peuvent être cochées.
#[derive(Clone, Copy, PartialEq)]
pub enum Coche<'a> {
    /// Une seule : en choisir une ferme la liste.
    Une,
    /// Autant qu'on veut, au moins une.
    Plusieurs,
    /// Autant qu'on veut, même aucune. Une première ligne, de ce nom, coche ou décoche tout.
    Toutes(&'a str),
}

/// Choix dans une liste qui s'ouvre : un bouton résume ce qui est coché, les lignes viennent
/// dessous. Elle défile au-delà de sept lignes. Renvoie vrai si un choix a changé.
///
/// Même taille pour toutes celles d'une page : `LISTE`, celle de la barre à régler. Dans une
/// ligne de titre, la hauteur des boutons d'à côté.
pub fn deroulant(ui: &mut Ui, nom: &str, resume: &str, taille: Vec2, sorte: Coche, noms: &[&str], on: &mut [bool]) -> bool {
    const LIGNE: f32 = 36.0;
    const BORD: f32 = 6.0;
    let ctx = ui.ctx().clone();
    let id = ui.id().with(("liste", nom));
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width().min(taille.x), taille.y), Sense::click());
    let ouverte = ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let h = survol(ui, &r);
    let t = ctx.animate_bool_with_time(id.with("ouverte"), ouverte, 0.15);
    let court = |p: &Painter, s: &str, f: FontId, c: Color32, l: f32| {
        let mut job = text::LayoutJob::simple_singleline(s.into(), f, c);
        job.wrap = text::TextWrapping::truncate_at_width(l);
        p.layout_job(job)
    };
    let p = ui.painter();
    let b = relief(p, rect, mix(blanc(24), blanc(42), h), 3.5, r.is_pointer_button_down_on());
    mot(p, b.left() + 15.0, b.center().y, court(p, resume, fort(TEXTE), BLANC, b.width() - 52.0), fort(TEXTE), BLANC);
    // La flèche se retourne quand la liste est ouverte.
    let (c, y) = (pos2(b.right() - 19.0, b.center().y), 2.5 - 5.0 * t);
    p.line(vec![c + vec2(-5.0, -y), c + vec2(0.0, y), c + vec2(5.0, -y)], Stroke::new(1.8_f32, BLANC));
    focus(ui, &r, 17);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, nom));
    if main_sur(r, true).clicked() {
        sound::play(Sound::Click);
        ctx.data_mut(|d| d.insert_temp(id, !ouverte));
        ctx.request_repaint();
        return false;
    }
    if !ouverte {
        return false;
    }
    // Lu avant : la mémoire d'egui est verrouillée le temps d'y écrire.
    let image = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(Id::new("liste ouverte"), image));
    let ecran = ctx.screen_rect();
    let nb = noms.len() + matches!(sorte, Coche::Toutes(_)) as usize;
    let vues = if nb > 8 { 7.5 } else { nb as f32 };
    // Exactement la largeur du bouton.
    let taille = vec2(rect.width(), 2.0 * BORD + LIGNE * vues);
    // Sous le bouton ; au-dessus s'il n'y a pas la place.
    let bas = rect.bottom() + 6.0;
    let y = if bas + taille.y > ecran.bottom() - 8.0 { (rect.top() - 6.0 - taille.y).max(8.0) } else { bas };
    let cadre = Rect::from_min_size(pos2(rect.left().min(ecran.right() - 8.0 - taille.x), y), taille);
    let mut fermer = ctx.input(|i| i.key_pressed(Key::Escape) || !i.focused);
    let (mut change, mut choisie) = (false, false);
    Area::new(id.with("cadre")).order(Order::Foreground).fixed_pos(Pos2::ZERO).show(&ctx, |ui| {
        let dehors = ui.allocate_rect(ecran, Sense::click());
        if (dehors.clicked() || dehors.secondary_clicked()) && !dehors.interact_pointer_pos().is_some_and(|p| cadre.contains(p)) {
            fermer = true;
        }
        panneau(ui, cadre, 14, 0.62);
        let accent = charte(ui.ctx()).accent;
        let seule = sorte == Coche::Plusieurs && on.iter().filter(|x| **x).count() == 1;
        let mut c = ui.new_child(UiBuilder::new().max_rect(cadre.shrink(BORD)).layout(Layout::top_down(Align::Min)));
        ScrollArea::vertical().id_salt(id.with("lignes")).max_height(LIGNE * vues).auto_shrink([false, false]).show(&mut c, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if nb as f32 > vues {
                // La barre de défilement a sa place, à droite des lignes.
                ui.set_max_width(ui.available_width() - 14.0);
            }
            let mut ligne = |ui: &mut Ui, i: usize, nom: &str, on: bool| {
                let libre = !(seule && on);
                let (l, x) = ui.allocate_exact_size(vec2(ui.available_width(), LIGNE), if libre { Sense::click() } else { Sense::hover() });
                let l = l.shrink2(vec2(0.0, 1.0));
                let h = if libre { survol(ui, &x) } else { 0.0 };
                let t = ui.ctx().animate_bool_with_time(id.with(("coche", i)), on, 0.18);
                let p = ui.painter();
                if h > 0.01 {
                    relief(p, l, blanc((38.0 * h) as u8), 2.0 * h, false);
                }
                let case = Rect::from_center_size(pos2(l.left() + 20.0, l.center().y), Vec2::splat(20.0));
                let case = if libre { choix(p, case, [t, h], 2.0, x.is_pointer_button_down_on()) } else { plat(p, case, teinte(&charte(p.ctx()), 0.0)) };
                icone(p, case.center().x - 6.0, case.center().y, crate::ico::CHECK, 12.0, sur_teinte(accent).gamma_multiply(t));
                let couleur = if libre { BLANC } else { discret() };
                mot(p, l.left() + 40.0, l.center().y, court(p, nom, moyen(TEXTE), couleur, l.width() - 46.0), moyen(TEXTE), couleur);
                focus(ui, &x, 17);
                x.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, libre, on, nom));
                let clic = main_sur(x, libre).clicked() && libre;
                if clic {
                    sound::play(Sound::Toggle);
                    change = true;
                }
                clic
            };
            if let Coche::Toutes(nom) = sorte {
                let plein = on.iter().all(|x| *x);
                if ligne(ui, noms.len(), nom, plein) {
                    on.fill(!plein);
                }
            }
            for (i, nom) in noms.iter().enumerate() {
                if ligne(ui, i, nom, on[i]) {
                    if sorte == Coche::Une {
                        on.fill(false);
                        choisie = true;
                    }
                    on[i] = !on[i];
                }
            }
        });
    });
    if fermer || choisie {
        ctx.data_mut(|d| d.insert_temp(id, false));
    }
    change
}

/// Couleur à choisir : une petite bille. Celle qui est choisie a un anneau.
pub fn bille(ui: &mut Ui, c: Color32, ico: &str, choisie: bool, nom: &str) -> bool {
    let (r, x) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let h = survol(ui, &x);
    let p = ui.painter();
    let b = relief(p, Rect::from_center_size(r.center(), Vec2::splat(23.0)), mix(c, Color32::WHITE, 0.14 * h), 2.5, x.is_pointer_button_down_on());
    if !ico.is_empty() {
        p.text(b.center(), Align2::CENTER_CENTER, ico, picto(13.0), sur(c));
    }
    if choisie {
        p.circle_stroke(r.center(), 15.0, Stroke::new(2.0_f32, BLANC));
    }
    focus(ui, &x, 17);
    x.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, choisie, nom));
    let clic = main_sur(x, true).on_hover_text(RichText::new(nom).font(moyen(PETIT))).clicked();
    if clic {
        sound::play(Sound::Click);
    }
    clic
}

/// Ligne à choisir dans une liste : un nom, et une précision à droite.
pub fn choix_ligne(ui: &mut Ui, nom: &str, precision: &str) -> bool {
    let (r, x) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let h = survol(ui, &x);
    let p = ui.painter();
    let b = relief(p, r.shrink2(vec2(4.0, 1.0)), mix(blanc(24), blanc(42), h), 2.5, x.is_pointer_button_down_on());
    p.text(b.left_center() + vec2(18.0, 0.0), Align2::LEFT_CENTER, nom, fort(TEXTE), BLANC);
    p.text(b.right_center() - vec2(18.0, 0.0), Align2::RIGHT_CENTER, precision, corps(PETIT), pose());
    focus(ui, &x, 20);
    x.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, nom));
    main_sur(x, true).clicked()
}

/// Appli ouverte. Croix : elle sera fermée. Plus : un clic l'ajoute. Coche : elle reste.
pub fn pastille(ui: &mut Ui, id: &str, nom: &str, info: &str, ferme: bool, actif: bool) -> bool {
    const H: f32 = MENU_H;
    let a = ui.painter().layout_no_wrap(nom.into(), moyen(PETIT), Color32::PLACEHOLDER);
    let b = ui.painter().layout_no_wrap(info.into(), corps(PETIT), Color32::PLACEHOLDER);
    let (rect, _) = ui.allocate_exact_size(vec2(a.size().x + b.size().x + if info.is_empty() { 37.0 } else { 43.0 }, H), Sense::hover());
    let r = ui.interact(rect, ui.id().with(("pastille", id)), if actif { Sense::click() } else { Sense::hover() });
    let h = if actif { survol(ui, &r) } else { 0.0 };
    let t = ui.ctx().animate_bool_with_time(r.id.with("on"), ferme, 0.18);
    let p = ui.painter();
    let k = H / 2.0;
    let accent = charte(ui.ctx()).accent;
    let rect = if actif { choix(p, rect, [t, h], 2.5, r.is_pointer_button_down_on()) } else { plat(p, rect, blanc(12)) };
    let c = if actif { pose() } else { discret() };
    let y = rect.center().y;
    let signe = if ferme { crate::ico::X } else if actif { crate::ico::PLUS } else { crate::ico::CHECK };
    icone(p, rect.left() + 9.0, y, signe, 12.0, mix(c, sur_teinte(accent), t));
    let aw = a.size().x;
    mot(p, rect.left() + 25.0, y, a, moyen(PETIT), BLANC);
    mot(p, rect.left() + 31.0 + aw, y, b, corps(PETIT), c);
    focus(ui, &r, k as u8);
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, actif, ferme, nom));
    let clic = main_sur(r, actif).clicked() && actif;
    if clic {
        sound::play(Sound::Toggle);
    }
    clic
}
