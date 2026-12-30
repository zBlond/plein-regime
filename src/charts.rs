//! Graphiques : camemberts, courbes, barres. Une couleur désigne toujours la
//! même chose : l'accent, c'est le jeu ; les gris, le reste du PC.

use eframe::egui::*;

use crate::langue::mot;
use crate::theme::*;
use crate::trace::Trace;

pub struct Slice {
    pub name: &'static str,
    pub value: f32,
    pub color: Color32,
}

/// Couleurs des parts : jeu, applis, Windows, libre.
pub fn part_colors(accent: Color32) -> [Color32; 4] {
    [accent, blanc(205), blanc(112), blanc(26)]
}

/// Camembert évidé. Les parts sont entre 0 et 1, le reste est « libre ».
pub fn donut(ui: &mut Ui, id: &str, taille: f32, parts: &[Slice], centre: &str, sous: &str) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(taille), Sense::hover());
    let c = rect.center();
    let ep = taille * 0.135;
    let r = taille / 2.0 - ep / 2.0 - 1.0;
    let total: f32 = parts.iter().map(|s| s.value).sum::<f32>().max(1.0);
    let haut = -std::f32::consts::FRAC_PI_2;
    let survole = resp.hover_pos().and_then(|p| {
        let d = p - c;
        ((r - ep)..(r + ep)).contains(&d.length()).then(|| (d.angle() - haut).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU)
    });
    let p = ui.painter();
    // Une part seule fait tout le tour : l'anneau se referme, sans fente.
    let seule = parts.iter().any(|s| s.value / total > 0.997);
    let arc = |a: f32, b: f32, ep: f32, col: Color32| {
        // 2 px d'espace entre les parts.
        let gap = if seule { -0.001 } else { 1.2 / r / std::f32::consts::TAU };
        let (a, b) = (a + gap, b - gap);
        if b <= a {
            return;
        }
        let n = ((b - a) * 96.0).ceil().max(2.0) as usize;
        let pts = (0..=n).map(|i| {
            let t = haut + std::f32::consts::TAU * (a + (b - a) * i as f32 / n as f32);
            c + Vec2::angled(t) * r
        });
        p.add(Shape::line(pts.collect(), Stroke::new(ep, col)));
    };
    let mut at = 0.0;
    let mut bulle = None;
    for (i, s) in parts.iter().enumerate() {
        let v = ui.ctx().animate_value_with_time(ui.id().with((id, i)), s.value / total, duree(ui.ctx(), 0.4));
        let ici = survole.is_some_and(|t| t >= at && t < at + v);
        if ici {
            bulle = Some(format!("{} : {:.0} %", s.name, s.value * 100.0));
        }
        arc(at, at + v, ep, s.color);
        at += v;
    }
    if at < 0.997 {
        arc(at, 1.0, ep, blanc(24));
        if bulle.is_none() && survole.is_some_and(|t| t >= at) {
            bulle = Some(dire!("Libre : {:.0} %", "Free: {:.0} %", (1.0 - at) * 100.0));
        }
    }
    // Le nombre seul, au milieu, ou avec un mot dessous.
    let dy = if sous.is_empty() { 0.0 } else { 9.0 };
    p.text(c - vec2(0.0, dy), Align2::CENTER_CENTER, centre, gras(if taille < 116.0 { MOYEN } else { GROS }), BLANC);
    if !sous.is_empty() {
        p.text(c + vec2(0.0, 14.0), Align2::CENTER_CENTER, sous, corps(PETIT), discret());
    }
    if let Some(b) = bulle {
        resp.on_hover_text_at_pointer(RichText::new(b).font(moyen(PETIT)));
    }
}

/// Courbe remplie, de 0 à 100 %, qui avance de droite à gauche. Chaque point est
/// (il y a combien de secondes, valeur).
pub fn courbe(ui: &mut Ui, r: Rect, v: &[(f32, f32)], duree_vue: f32, col: Color32) {
    let p = ui.painter().with_clip_rect(r.expand(5.0));
    p.hline(r.x_range(), r.bottom(), Stroke::new(1.0_f32, blanc(34)));
    let pas = r.width() / duree_vue;
    // Le dernier point reste collé à droite entre deux mesures.
    let zero = v.last().map_or(0.0, |x| x.0);
    let place = |(age, x): &(f32, f32)| pos2(r.right() - (age - zero) * pas, r.bottom() - x.clamp(0.0, 1.0) * r.height());
    let v: Vec<(f32, f32)> = v.iter().copied().filter(|q| place(q).x >= r.left()).collect();
    let ages: Vec<f32> = v.iter().map(|q| q.0).collect();
    let Some(fin) = v.last().map(place).filter(|_| v.len() > 1) else { return };
    for pts in suites(&ages).into_iter().filter(|s| s.len() > 1).map(|s| v[s].iter().map(place).collect::<Vec<Pos2>>()) {
        let mut m = Mesh::default();
        for q in &pts {
            // Dégradé vertical : dense sous la ligne, transparent en bas.
            let a = (r.bottom() - q.y) / r.height();
            m.colored_vertex(*q, col.gamma_multiply(0.10 + 0.32 * a));
            m.colored_vertex(pos2(q.x, r.bottom()), col.gamma_multiply(0.02));
        }
        for i in 0..pts.len() as u32 - 1 {
            let b = i * 2;
            m.add_triangle(b, b + 1, b + 2);
            m.add_triangle(b + 1, b + 2, b + 3);
        }
        p.add(m);
        p.add(Shape::line(pts, Stroke::new(2.0_f32, col)));
    }
    p.circle_filled(fin, 3.5, col);
    // Lecture au survol.
    let resp = ui.interact(r, ui.id().with(("courbe", r.top() as i32)), Sense::hover());
    let Some(h) = resp.hover_pos() else { return };
    let Some(q) = lue(&ages, zero + (r.right() - h.x) / pas).map(|i| v[i]) else { return muet(&p, r, h.x, resp) };
    let (ou, ago) = (place(&q), (q.0 - zero).round());
    p.vline(ou.x, r.y_range(), Stroke::new(1.0_f32, blanc(90)));
    p.circle_filled(ou, 4.0, BLANC);
    resp.on_hover_text_at_pointer(RichText::new(dire!("{:.0} °C, il y a {ago:.0} s", "{:.0} °C, {ago:.0} s ago", q.1 * 100.0)).font(moyen(PETIT)));
}

/// Au-delà de ce silence, en secondes, l'appli ne mesurait pas : elle était réduite.
const TROU: f32 = 8.0;

/// Suites de mesures sans trou. `ages` : du plus vieux au plus récent.
fn suites(ages: &[f32]) -> Vec<std::ops::Range<usize>> {
    let mut out = vec![];
    let mut debut = 0;
    for i in 1..=ages.len() {
        if i == ages.len() || ages[i - 1] - ages[i] > TROU {
            out.push(debut..i);
            debut = i;
        }
    }
    out
}

/// Mesure à lire pour un moment donné. Rien s'il tombe dans un trou.
fn lue(ages: &[f32], age: f32) -> Option<usize> {
    let i = (0..ages.len()).min_by(|a, b| (ages[*a] - age).abs().total_cmp(&(ages[*b] - age).abs()))?;
    ((ages[i] - age).abs() <= TROU / 2.0).then_some(i)
}

/// Essai : le trait de lecture ne se colle plus au bord d'un trou.
pub fn hole_check() -> bool {
    // Mesuré il y a 90 à 70 s, puis depuis 20 s seulement.
    let ages: Vec<f32> = (70..=90).rev().chain((0..=20).rev()).map(|a| a as f32).collect();
    suites(&ages) == [0..21, 21..42] && suites(&[]).is_empty() && suites(&[3.0]) == [0..1]
        && lue(&ages, 45.0).is_none() && lue(&ages, 75.2) == Some(15) && lue(&ages, 0.0) == Some(41) && lue(&ages, 119.0).is_none()
}

/// Une mesure en direct, de 0 à 100 %, qui avance de droite à gauche : le jeu en bas, les applis
/// par-dessus, puis le reste. Chaque point est (il y a combien de secondes, les trois parts,
/// débit). `lire` : ce que dit la bulle, sous le curseur.
pub fn direct(ui: &mut Ui, r: Rect, v: &[(f32, [f32; 3], f64)], duree_vue: f32, cols: [Color32; 3], lire: impl Fn([f32; 3], f64) -> String) {
    const ECHELLE: f32 = 42.0;
    let r = Rect::from_min_max(pos2(r.left() + ECHELLE, r.top() + 6.0), pos2(r.right() - 4.0, r.bottom() - 20.0));
    let p = ui.painter().clone();
    for (part, clair) in [(0.0, 44), (0.5, 18), (1.0, 18)] {
        let y = r.bottom() - part * r.height();
        p.hline(r.x_range(), y, Stroke::new(1.0_f32, blanc(clair)));
        p.text(pos2(r.left() - 8.0, y), Align2::RIGHT_CENTER, format!("{:.0} %", part * 100.0), corps(PETIT), discret());
    }
    let bas = r.bottom() + 13.0;
    p.text(pos2(r.left(), bas), Align2::LEFT_CENTER, dire!("il y a {:.0} min", "{:.0} min ago", duree_vue / 60.0), corps(PETIT), discret());
    p.text(pos2(r.right(), bas), Align2::RIGHT_CENTER, mot("maintenant", "now"), corps(PETIT), discret());
    let p = p.with_clip_rect(r.expand2(vec2(0.0, 3.0)));
    let pas = r.width() / duree_vue;
    // Le dernier point reste collé à droite entre deux mesures.
    let zero = v.last().map_or(0.0, |x| x.0);
    let x = |age: f32| r.right() - (age - zero) * pas;
    let y = |t: f32| r.bottom() - t.clamp(0.0, 1.0) * r.height();
    if v.len() < 2 {
        return;
    }
    let ages: Vec<f32> = v.iter().map(|q| q.0).collect();
    // Chaque part est posée sur celles d'avant.
    let haut = |q: &[f32; 3], k: usize| q[..k].iter().sum::<f32>();
    for k in 0..3 {
        if v.iter().all(|q| q.1[k] < 0.002) {
            continue;
        }
        for v in suites(&ages).into_iter().filter(|s| s.len() > 1).map(|s| &v[s]) {
            let mut m = Mesh::default();
            for (age, q, _) in v {
                m.colored_vertex(pos2(x(*age), y(haut(q, k + 1))), cols[k].gamma_multiply(0.42));
                m.colored_vertex(pos2(x(*age), y(haut(q, k))), cols[k].gamma_multiply(0.24));
            }
            for i in 0..v.len() as u32 - 1 {
                let b = i * 2;
                m.add_triangle(b, b + 1, b + 2);
                m.add_triangle(b + 1, b + 2, b + 3);
            }
            p.add(m);
            p.add(Shape::line(v.iter().map(|(age, q, _)| pos2(x(*age), y(haut(q, k + 1)))).collect(), Stroke::new(2.0_f32, cols[k])));
        }
    }
    // Lecture au survol : les trois parts au même moment.
    let resp = ui.interact(r, ui.id().with("direct"), Sense::hover());
    let Some(h) = resp.hover_pos() else { return };
    let Some((age, q, debit)) = lue(&ages, zero + (r.right() - h.x) / pas).map(|i| &v[i]) else {
        return muet(&p, r, h.x, resp);
    };
    p.vline(x(*age), r.y_range(), Stroke::new(1.0_f32, blanc(90)));
    p.circle_filled(pos2(x(*age), y(haut(q, 3))), 4.0, BLANC);
    let ago = (age - zero).round();
    resp.on_hover_text_at_pointer(RichText::new(dire!("{}\nIl y a {ago:.0} s", "{}\n{ago:.0} s ago", lire(*q, *debit))).font(moyen(PETIT)));
}

/// Lecture là où l'appli ne mesurait pas : le trait suit quand même la souris.
fn muet(p: &Painter, r: Rect, x: f32, resp: Response) {
    p.vline(x, r.y_range(), Stroke::new(1.0_f32, blanc(44)));
    resp.on_hover_text_at_pointer(RichText::new(mot("Pas de mesure", "No reading")).font(moyen(PETIT)));
}

/// Nombre qui glisse vers sa nouvelle valeur au lieu de sauter.
pub fn compteur(ui: &Ui, id: impl std::hash::Hash, v: f32) -> f32 {
    ui.ctx().animate_value_with_time(ui.id().with(id), v, duree(ui.ctx(), 0.4))
}

/// Une mesure en deux colonnes : son nom, puis la hauteur (de 0 à 1) et le nombre de chacune.
/// Sans valeur, il ne reste que l'emplacement.
pub struct Paire<'a> {
    pub nom: &'a str,
    pub valeurs: [Option<(f32, String)>; 2],
}

/// Une colonne : la couleur s'éteint vers le bas, sous un bord vif. Le même dessin que la
/// courbe en direct, sans relief.
fn colonne(p: &Painter, r: Rect, col: Color32, dense: f32) {
    const PAS: usize = 8;
    let k = 9.0_f32.min(r.height()).min(r.width() / 2.0);
    let couleur = |y: f32| col.gamma_multiply(dense * (1.0 - 0.86 * ((y - r.top()) / r.height().max(1.0)).clamp(0.0, 1.0)));
    // Le haut arrondi, tranche par tranche, puis le reste d'un seul tenant.
    let coin = |i: usize| {
        let a = i as f32 / PAS as f32 * std::f32::consts::FRAC_PI_2;
        (k * (1.0 - a.sin()), r.top() + k * (1.0 - a.cos()))
    };
    let mut m = Mesh::default();
    for (x, y) in (0..=PAS).map(coin).chain((1..=6).map(|i| (0.0, r.top() + k + (r.height() - k) * i as f32 / 6.0))) {
        m.colored_vertex(pos2(r.left() + x, y), couleur(y));
        m.colored_vertex(pos2(r.right() - x, y), couleur(y));
    }
    for i in 0..(PAS + 6) as u32 {
        let b = i * 2;
        m.add_triangle(b, b + 1, b + 2);
        m.add_triangle(b + 1, b + 2, b + 3);
    }
    p.add(m);
    // Le bord : vif en haut, il s'efface en descendant sur les côtés.
    let vif = mix(col, Color32::WHITE, 0.25);
    let gauche: Vec<Pos2> = (0..=PAS).rev().map(coin).map(|(x, y)| pos2(r.left() + x, y)).collect();
    let droite = (0..=PAS).map(coin).map(|(x, y)| pos2(r.right() - x, y));
    p.add(Shape::line(gauche.into_iter().chain(droite).collect(), Stroke::new(2.0_f32, vif)));
    let mut m = Mesh::default();
    for (i, x) in [r.left(), r.right()].into_iter().enumerate() {
        let b = i as u32 * 4;
        for (y, c) in [(r.top() + k, vif), (r.bottom(), Color32::TRANSPARENT)] {
            m.colored_vertex(pos2(x - 0.9, y), c);
            m.colored_vertex(pos2(x + 0.9, y), c);
        }
        m.add_triangle(b, b + 1, b + 2);
        m.add_triangle(b + 1, b + 2, b + 3);
    }
    if r.height() > k {
        p.add(m);
    }
}

/// Colonnes côte à côte, par paires.
pub fn paires(ui: &Ui, r: Rect, v: &[Paire], cols: [Color32; 2]) {
    const NOMBRE: f32 = 26.0;
    const NOM: f32 = 22.0;
    let p = ui.painter();
    let zone = Rect::from_min_max(pos2(r.left(), r.top() + NOMBRE), pos2(r.right(), r.bottom() - NOM));
    for part in [0.5, 1.0] {
        p.hline(zone.x_range(), zone.bottom() - part * zone.height(), Stroke::new(1.0_f32, blanc(16)));
    }
    let part = zone.width() / v.len() as f32;
    let large = (part * 0.36).min(62.0).round();
    for (i, q) in v.iter().enumerate() {
        let milieu = (zone.left() + part * (i as f32 + 0.5)).round();
        for (k, v) in q.valeurs.iter().enumerate() {
            let x = milieu + if k == 0 { -large - 4.0 } else { 4.0 };
            let h = (compteur(ui, ("colonne", i, k), v.as_ref().map_or(0.0, |v| v.0.clamp(0.0, 1.0))) * zone.height()).round();
            if h > 1.0 {
                colonne(p, Rect::from_min_max(pos2(x, zone.bottom() - h), pos2(x + large, zone.bottom())), cols[k], [0.85, 0.52][k]);
            }
            let (dit, c) = v.as_ref().map_or(("–", discret()), |v| (v.1.as_str(), BLANC));
            p.text(pos2(x + large / 2.0, zone.bottom() - h - 13.0), Align2::CENTER_CENTER, dit, gras(SECTION), c);
        }
        p.text(pos2(milieu, r.bottom() - 8.0), Align2::CENTER_CENTER, q.nom, corps(PETIT), discret());
    }
    p.hline(zone.x_range(), zone.bottom(), Stroke::new(1.0_f32, blanc(44)));
}

/// Barre horizontale avec son nom et sa valeur.
pub fn barre(ui: &mut Ui, id: &str, nom: &str, valeur: &str, part: f32, col: Color32) -> Response {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
    let p = ui.painter();
    p.text(r.left_top() + vec2(0.0, 10.0), Align2::LEFT_CENTER, nom, corps(TEXTE), discret());
    p.text(r.right_top() + vec2(0.0, 10.0), Align2::RIGHT_CENTER, valeur, fort(TEXTE), BLANC);
    let piste = Rect::from_min_max(pos2(r.left(), r.bottom() - 9.0), pos2(r.right(), r.bottom() - 1.0));
    pilule(p, piste, blanc(24));
    let t = ui.ctx().animate_value_with_time(ui.id().with(id), part.clamp(0.0, 1.0), 0.5);
    if t > 0.01 {
        p.rect_filled(Rect::from_min_size(piste.min, vec2(piste.width() * t, 8.0)), CornerRadius::same(4), col);
    }
    resp
}

/// Colonnes : un seul ton, valeur au-dessus, nom en dessous.
pub fn colonnes(ui: &mut Ui, r: Rect, v: &[(&str, u64)], col: Color32, lire: impl Fn(u64) -> String) {
    let max = v.iter().map(|x| x.1).max().unwrap_or(0).max(1) as f32;
    let pas = r.width() / v.len() as f32;
    let base = r.bottom() - 22.0;
    let h = base - r.top() - 20.0;
    ui.painter().hline(r.x_range(), base, Stroke::new(1.0_f32, blanc(40)));
    for (i, (nom, x)) in v.iter().enumerate() {
        let cx = r.left() + pas * (i as f32 + 0.5);
        let t = ui.ctx().animate_value_with_time(ui.id().with(("col", i)), *x as f32 / max, 0.45);
        let w = (pas * 0.46).min(30.0);
        let p = ui.painter();
        if *x > 0 {
            let b = Rect::from_min_max(pos2(cx - w / 2.0, base - (h * t).max(3.0)), pos2(cx + w / 2.0, base));
            p.rect_filled(b, CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 }, col);
            p.text(pos2(cx, b.top() - 10.0), Align2::CENTER_CENTER, lire(*x), moyen(PETIT), BLANC);
        }
        p.text(pos2(cx, base + 12.0), Align2::CENTER_CENTER, *nom, corps(PETIT), discret());
    }
}

/// Une partie sur la courbe de progression.
pub struct Point {
    pub valeur: f32,
    pub boost: bool,
    pub jour: String,
    pub detail: String,
}

fn repere(p: &Painter, c: Pos2, boost: bool, col: Color32, r: f32) {
    if boost {
        p.circle_filled(c, r, col);
    } else {
        // Un anneau : le mode se voit même sans la couleur.
        p.circle(c, r - 1.0, NOIR, Stroke::new(2.0_f32, BLANC));
    }
}

/// Bornes rondes autour des valeurs, avec trois lignes repères au plus.
fn echelle(v: &[Point]) -> (f32, f32) {
    let (lo, hi) = v.iter().fold((f32::MAX, 0f32), |(a, b), p| (a.min(p.valeur), b.max(p.valeur)));
    let pas = if hi - lo > 60.0 { 40.0 } else { 20.0 };
    let bas = ((lo - 4.0) / pas).floor().max(0.0) * pas;
    let haut = ((hi + 4.0) / pas).ceil() * pas;
    (bas, haut.max(bas + 2.0 * pas))
}

/// Images par seconde, partie après partie : une ligne, un point par partie, et la date de
/// la première et de la dernière.
pub fn progression(ui: &mut Ui, r: Rect, v: &[Point], col: Color32) {
    let (bas, haut) = echelle(v);
    let zone = Rect::from_min_max(pos2(r.left() + 34.0, r.top() + 8.0), pos2(r.right() - 8.0, r.bottom() - 20.0));
    let y = |x: f32| zone.bottom() - (x - bas) / (haut - bas) * zone.height();
    let p = ui.painter().clone();
    let lignes = if (haut - bas) / 20.0 <= 3.0 { ((haut - bas) / 20.0) as usize } else { 2 };
    for i in 0..=lignes {
        let x = bas + (haut - bas) * i as f32 / lignes as f32;
        p.hline(zone.x_range(), y(x), Stroke::new(1.0_f32, blanc(if i == 0 { 44 } else { 20 })));
        p.text(pos2(zone.left() - 10.0, y(x)), Align2::RIGHT_CENTER, format!("{x:.0}"), corps(PETIT), discret());
    }
    let n = v.len();
    let pts: Vec<Pos2> = v.iter().enumerate().map(|(i, q)| pos2(zone.left() + 10.0 + (zone.width() - 20.0) * i as f32 / (n - 1).max(1) as f32, y(q.valeur))).collect();
    p.add(Shape::line(pts.clone(), Stroke::new(2.0_f32, blanc(84))));
    p.text(pos2(pts[0].x, zone.bottom() + 12.0), Align2::CENTER_CENTER, &v[0].jour, corps(PETIT), discret());
    if v[n - 1].jour != v[0].jour {
        p.text(pos2(pts[n - 1].x, zone.bottom() + 12.0), Align2::CENTER_CENTER, &v[n - 1].jour, corps(PETIT), discret());
    }
    let resp = ui.interact(zone.expand(8.0), ui.id().with("progression"), Sense::hover());
    let sous = resp.hover_pos().and_then(|h| (0..n).min_by(|a, b| (pts[*a].x - h.x).abs().total_cmp(&(pts[*b].x - h.x).abs())));
    for (i, (q, c)) in v.iter().zip(&pts).enumerate() {
        repere(&p, *c, q.boost, col, if sous == Some(i) { 7.0 } else { 5.0 });
    }
    // Le dernier résultat est écrit : c'est lui qu'on vient lire.
    if sous.is_none_or(|i| i + 1 == n) {
        let dy = if pts[n - 1].y < zone.top() + 20.0 { 16.0 } else { -16.0 };
        p.text(pts[n - 1] + vec2(0.0, dy), Align2::CENTER_CENTER, format!("{:.0}", v[n - 1].valeur), fort(TEXTE), BLANC);
    }
    if let Some(i) = sous {
        resp.on_hover_text_at_pointer(RichText::new(&v[i].detail).font(moyen(PETIT)));
    }
}

/// Légende des points de la courbe : plein avec boost, anneau sans.
pub fn reperes(ui: &mut Ui, items: &[(&str, bool)], col: Color32) {
    for (n, boost) in items {
        let g = ui.painter().layout_no_wrap((*n).into(), corps(TEXTE), discret());
        let (r, _) = ui.allocate_exact_size(vec2(18.0 + g.size().x, 20.0), Sense::hover());
        repere(ui.painter(), pos2(r.left() + 6.0, r.center().y), *boost, col, 5.0);
        ui.painter().galley(pos2(r.left() + 18.0, r.center().y - g.size().y / 2.0), g, discret());
    }
}

/// Repères de couleur suivis de leur nom : en ligne ou en colonne, selon la mise en page.
pub fn legende(ui: &mut Ui, items: &[(impl AsRef<str>, Color32)]) {
    for (n, c) in items {
        let g = ui.painter().layout_no_wrap(n.as_ref().into(), corps(TEXTE), discret());
        let (r, _) = ui.allocate_exact_size(vec2(18.0 + g.size().x + 6.0, 20.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(Rect::from_center_size(pos2(r.left() + 5.0, r.center().y), Vec2::splat(10.0)), CornerRadius::same(3), *c);
        p.galley(pos2(r.left() + 18.0, r.center().y - g.size().y / 2.0), g, discret());
    }
}

/// Déroulé d'une partie : images par seconde, mémoire et température, l'une sous l'autre, sur
/// la même échelle de temps. Au survol, un trait lit les trois au même moment : renvoie ce qu'il lit.
pub fn deroule(ui: &mut Ui, r: Rect, t: &Trace, creux: Option<usize>, col: Color32, temps: fn(u64) -> String) -> Option<String> {
    const NOMS: f32 = 118.0;
    const ECHELLE: f32 = 34.0;
    let n = t.len();
    let axe = 22.0;
    let ecart = 26.0;
    let h = r.height() - axe - 2.0 * ecart;
    let (h1, h2) = ((h * 0.54).round(), (h * 0.23).round());
    let gauche = r.left() + NOMS + ECHELLE;
    let rangee = |y: f32, h: f32| Rect::from_min_max(pos2(gauche, r.top() + y), pos2(r.right() - 6.0, r.top() + y + h));
    let zones = [rangee(6.0, h1 - 6.0), rangee(h1 + ecart, h2), rangee(h1 + h2 + 2.0 * ecart, h2)];
    let x = |i: usize| zones[0].left() + (i as f32 + 0.5) / n as f32 * zones[0].width();
    let ici = |i: usize| ((i as f32 + 0.5) * t.step as f32) as u64;
    let bornes = |v: &[u8], haut: Option<f32>| {
        let vus = v.iter().filter(|x| **x > 0).map(|x| *x as f32);
        let (lo, hi) = vus.fold((f32::MAX, 0f32), |(a, b), x| (a.min(x), b.max(x)));
        let bas = ((lo.min(hi) - 6.0) / 10.0).floor().max(0.0) * 10.0;
        (bas, haut.unwrap_or(((hi + 4.0) / 10.0).ceil() * 10.0).max(bas + 10.0))
    };
    let plafond = (t.fps.iter().copied().max().unwrap_or(0) as f32 / 20.0).ceil().max(1.0) * 20.0;
    let echelles = [(0.0, plafond), bornes(&t.memory, Some(100.0)), bornes(&t.heat, None)];
    let y = |k: usize, v: f32| zones[k].bottom() - ((v - echelles[k].0) / (echelles[k].1 - echelles[k].0)).clamp(0.0, 1.0) * zones[k].height();
    let p = ui.painter().clone();

    // Les moments hors du jeu, derrière tout le reste.
    let demi = zones[0].width() / n as f32 / 2.0;
    let mut debut = None;
    for i in 0..=n {
        match (i < n && t.away[i] > 0, debut) {
            (true, None) => debut = Some(i),
            (false, Some(d)) => {
                p.rect_filled(Rect::from_x_y_ranges((x(d) - demi)..=(x(i - 1) + demi), zones[0].y_range()), 0.0, blanc(16));
                debut = None;
            }
            _ => {}
        }
    }
    let noms = [mot("Images/s", "FPS"), mot("Mémoire", "Memory"), mot("Température", "Temperature")];
    let unites = ["", " %", "°"];
    for (k, z) in zones.iter().enumerate() {
        let (bas, haut) = echelles[k];
        p.text(pos2(r.left(), z.top()), Align2::LEFT_CENTER, noms[k], corps(TEXTE), BLANC);
        let milieu = (k == 0).then_some((bas + haut) / 2.0);
        for v in [Some(bas), milieu, Some(haut)].into_iter().flatten() {
            p.hline(z.x_range(), y(k, v), Stroke::new(1.0_f32, blanc(if v == bas { 44 } else { 20 })));
            p.text(pos2(z.left() - 8.0, y(k, v)), Align2::RIGHT_CENTER, format!("{v:.0}{}", unites[k]), corps(PETIT), discret());
        }
    }

    // Images par seconde : la moyenne en trait, et l'écart jusqu'au plus bas en ombre.
    let vu = |i: usize| t.fps[i] > 0 && t.away[i] == 0;
    let mut m = Mesh::default();
    for i in (1..n).filter(|i| vu(*i) && vu(*i - 1)) {
        let b = m.vertices.len() as u32;
        for j in [i - 1, i] {
            m.colored_vertex(pos2(x(j), y(0, t.fps[j] as f32)), col.gamma_multiply(0.30));
            m.colored_vertex(pos2(x(j), y(0, t.low[j].min(t.fps[j]) as f32)), col.gamma_multiply(0.30));
        }
        m.add_triangle(b, b + 1, b + 2);
        m.add_triangle(b + 1, b + 2, b + 3);
    }
    p.add(m);
    let trait_ = |k: usize, v: &dyn Fn(usize) -> Option<f32>, c: Color32| {
        let mut suite: Vec<Pos2> = vec![];
        for i in 0..=n {
            match (i < n).then(|| v(i)).flatten() {
                Some(q) => suite.push(pos2(x(i), y(k, q))),
                None => {
                    if suite.len() > 1 {
                        p.add(Shape::line(std::mem::take(&mut suite), Stroke::new(2.0_f32, c)));
                    }
                    suite.clear();
                }
            }
        }
    };
    trait_(0, &|i| vu(i).then(|| t.fps[i] as f32), col);
    trait_(1, &|i| (t.memory[i] > 0).then(|| t.memory[i] as f32), blanc(190));
    trait_(2, &|i| (t.heat[i] > 0).then(|| t.heat[i] as f32), blanc(190));
    // Une saccade : un petit trait posé sur la ligne du bas.
    for i in (0..n).filter(|i| t.hitches[*i] > 0) {
        let h = 6.0 + 2.0 * (t.hitches[i].min(5) as f32);
        p.vline(x(i), (zones[0].bottom() - h)..=zones[0].bottom(), Stroke::new(2.0_f32, BLANC));
    }
    let total = n as u64 * t.step as u64;
    let bas = zones[2].bottom() + 14.0;
    for (part, ou) in [(0.0, Align2::LEFT_CENTER), (0.5, Align2::CENTER_CENTER), (1.0, Align2::RIGHT_CENTER)] {
        let s = if part == 0.0 { "0".to_string() } else { temps((total as f32 * part) as u64) };
        p.text(pos2(zones[2].left() + zones[2].width() * part, bas), ou, s, corps(PETIT), discret());
    }
    let resp = ui.interact(Rect::from_min_max(zones[0].min, pos2(zones[2].right(), zones[2].bottom())), ui.id().with("déroulé"), Sense::hover());
    let sous = resp.hover_pos().map(|h| (((h.x - zones[0].left()) / zones[0].width() * n as f32) as usize).min(n - 1));
    // Le plus gros creux est montré, sauf quand on lit un autre moment.
    if let Some(i) = creux.filter(|_| sous.is_none()) {
        let c = pos2(x(i), y(0, t.low[i] as f32));
        p.circle(c, 5.0, NOIR, Stroke::new(2.0_f32, BLANC));
        let (dx, ou) = if i * 5 > n * 4 { (-11.0, Align2::RIGHT_CENTER) } else { (11.0, Align2::LEFT_CENTER) };
        p.text(c + vec2(dx, 0.0), ou, format!("{}", t.low[i]), fort(TEXTE), BLANC);
    }
    if let Some(i) = sous {
        p.vline(x(i), zones[0].top()..=zones[2].bottom(), Stroke::new(1.0_f32, blanc(90)));
        if vu(i) {
            p.circle_filled(pos2(x(i), y(0, t.fps[i] as f32)), 4.0, BLANC);
        }
        for (k, v) in [(1, t.memory[i]), (2, t.heat[i])] {
            if v > 0 {
                p.circle_filled(pos2(x(i), y(k, v as f32)), 4.0, BLANC);
            }
        }
        let mut s = dire!("À {} : ", "At {}: ", temps(ici(i)));
        if t.away[i] > 0 {
            s += mot("hors du jeu, ", "out of the game, ");
        } else if vu(i) {
            s += &dire!("{} images/s, {} au plus bas, ", "{} fps, {} at the lowest, ", t.fps[i], t.low[i]);
        }
        s += &dire!("mémoire à {} %", "memory at {} %", t.memory[i]);
        if t.heat[i] > 0 {
            s += &format!(", {} °C", t.heat[i]);
        }
        match t.hitches[i] {
            0 => {}
            1 => s += mot(", 1 saccade", ", 1 stutter"),
            q => s += &dire!(", {q} saccades", ", {q} stutters"),
        }
        return Some(s);
    }
    None
}

/// Ce que veulent dire les signes du déroulé.
pub fn legende_deroule(ui: &mut Ui, col: Color32, saccades: bool, absent: bool) {
    let mut un = |nom: &str, dessin: &dyn Fn(&Painter, Pos2)| {
        let g = ui.painter().layout_no_wrap(nom.into(), corps(PETIT), discret());
        let (r, _) = ui.allocate_exact_size(vec2(20.0 + g.size().x, 20.0), Sense::hover());
        dessin(ui.painter(), pos2(r.left() + 6.0, r.center().y));
        ui.painter().galley(pos2(r.left() + 20.0, r.center().y - g.size().y / 2.0), g, discret());
    };
    un(mot("Moyenne", "Average"), &|p, c| {
        p.hline((c.x - 7.0)..=(c.x + 7.0), c.y, Stroke::new(2.0_f32, col));
    });
    un(mot("Plus bas", "Lowest"), &|p, c| {
        p.rect_filled(Rect::from_center_size(c, vec2(14.0, 10.0)), 2.0, col.gamma_multiply(0.30));
    });
    if saccades {
        un(mot("Saccade", "Stutter"), &|p, c| {
            p.vline(c.x, (c.y - 5.0)..=(c.y + 5.0), Stroke::new(2.0_f32, BLANC));
        });
    }
    if absent {
        un(mot("Hors du jeu", "Out of the game"), &|p, c| {
            p.rect_filled(Rect::from_center_size(c, vec2(14.0, 14.0)), 2.0, blanc(36));
        });
    }
}
