//! Historique des parties, sur ce PC uniquement.

use std::cell::LazyCell;

use crate::langue::mot;
use crate::tidy;
use serde::{Deserialize, Serialize};

use crate::config::{load_json, save_dense, Options, Profile};
use crate::fps::Score;
use crate::limits::{self, Limit};
use crate::metrics::Parts;
use crate::trace::Trace;
use crate::win::{self, Date};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Play {
    pub id: String,
    pub name: String,
    pub date: Date,
    pub secs: u64,
    /// Faux pour une partie témoin, jouée sans boost.
    pub boosted: bool,
    pub fps: Option<Score>,
    pub freed: u64,
    pub heat: Option<f32>,
    /// Mémoire, processeur, carte graphique : moyenne de la partie.
    pub parts: [Option<Parts>; 3],
    /// Ce qui a freiné la partie, et quoi changer.
    pub limit: Option<Limit>,
    /// Limite de watts de la carte graphique pendant la partie.
    pub watts: Option<f32>,
    /// Réglages du boost. Vide avant la 2.7, et pour une partie sans boost.
    pub setup: Option<Setup>,
    /// Mémoire réservée par le jeu, au plus haut.
    pub wanted: u64,
    /// Déroulé, pour les parties récentes. Rien avant la 2.8.
    pub trace: Option<Trace>,
}

/// Ce qui, dans le boost, peut changer les images par seconde.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    pub options: Options,
    pub resolution: Option<(u32, u32)>,
}

impl Setup {
    pub fn of(p: &Profile) -> Setup {
        Setup { options: p.options, resolution: p.resolution }
    }
    pub fn name(&self) -> String {
        let o = if self.options == Options::MAX {
            "Maximum"
        } else if self.options == Options::BALANCED {
            mot("Équilibré", "Balanced")
        } else {
            mot("Perso", "Custom")
        };
        self.resolution.map_or(o.into(), |(w, h)| format!("{o}, {w} × {h}"))
    }
}

impl Play {
    /// Nom du réglage joué. Rien si on ne le connaît pas.
    fn setup_name(&self) -> Option<String> {
        if self.boosted { self.setup.map(|s| s.name()) } else { Some(mot("Sans boost", "No boost").into()) }
    }
}

const FILE: &str = "historique.json";
/// Parties gardées. Au-delà, la plus ancienne s'efface.
const KEEP: usize = 100;
/// Temps de jeu des parties effacées, pour que les totaux restent justes.
const OLDER: &str = "temps.json";
/// Parties dont on garde le déroulé.
const TRACES: usize = 80;

pub fn load() -> Vec<Play> {
    let mut v: Vec<Play> = load_json(FILE).unwrap_or_default();
    let total = win::memory().total;
    let lighten = LazyCell::new(tidy::left);
    v.iter_mut().for_each(|p| limits::revise(p, total, &|| *lighten));
    v
}

/// Numéro du jeu, son nom, son temps en secondes.
pub type Time = (String, String, u64);

pub fn older() -> Vec<Time> {
    load_json(OLDER).unwrap_or_default()
}

fn count(out: &mut Vec<Time>, p: &Play) {
    match out.iter_mut().find(|o| o.0 == p.id) {
        Some(o) => o.2 += p.secs,
        None => out.push((p.id.clone(), p.name.clone(), p.secs)),
    }
}

pub fn add(p: Play) -> Vec<Play> {
    let mut v = load();
    v.push(p);
    let extra = v.len().saturating_sub(KEEP);
    if extra > 0 {
        let mut gone = older();
        v.drain(..extra).for_each(|p| count(&mut gone, &p));
        save_dense(OLDER, &gone);
    }
    // Le détail d'une vieille partie ne sert plus : le fichier reste petit.
    let old = v.len().saturating_sub(TRACES);
    v[..old].iter_mut().for_each(|p| p.trace = None);
    save_dense(FILE, &v);
    v
}

/// Efface une partie, et la rend avec sa place pour pouvoir la remettre. Son temps ne compte
/// plus nulle part.
pub fn remove(p: &Play) -> Option<(usize, Play)> {
    let mut v = load();
    let when = |p: &Play| (day_number(&p.date), p.date.h, p.date.mi, p.secs);
    let i = v.iter().position(|q| q.id == p.id && when(q) == when(p))?;
    let gone = v.remove(i);
    save_dense(FILE, &v).then_some((i, gone))
}

pub fn put_back(i: usize, p: Play) {
    let mut v = load();
    v.insert(i.min(v.len()), p);
    save_dense(FILE, &v);
}

/// Numéro du jour depuis le 1er janvier 1970 (un jeudi).
pub fn day_number(d: &Date) -> i64 {
    let (y, m) = (d.y as i64 - (d.mo <= 2) as i64, d.mo as i64);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d.d as i64 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn weekday(day: i64) -> &'static str {
    let i = day.rem_euclid(7) as usize;
    mot(["jeu.", "ven.", "sam.", "dim.", "lun.", "mar.", "mer."][i], ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][i])
}

/// Temps de jeu des 7 derniers jours, en secondes : (jour, durée).
pub fn last_week(v: &[Play], today: &Date) -> Vec<(&'static str, u64)> {
    let t = day_number(today);
    (t - 6..=t).map(|d| (weekday(d), v.iter().filter(|p| day_number(&p.date) == d).map(|p| p.secs).sum())).collect()
}

/// Temps de jeu par jeu, du plus joué au moins joué, parties effacées comprises.
pub fn by_game(v: &[Play], older: &[Time]) -> Vec<Time> {
    let mut out = older.to_vec();
    v.iter().for_each(|p| count(&mut out, p));
    out.sort_by_key(|o| std::cmp::Reverse(o.2));
    out
}

/// Assez long pour lisser les chargements et les changements de décor.
const LONG: u64 = 8 * 60;

/// Peut-on croire l'écart entre les parties avec et sans boost ?
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Proof {
    /// Aucune partie de ce genre.
    Missing,
    /// Des parties trop courtes, dans ce mode.
    Short { boosted: bool },
    /// Elles varient plus entre elles que l'écart à mesurer.
    Mixed,
    /// Gain en pour cent, et nombre de parties sans puis avec.
    Solid(f32, usize, usize),
}

/// Images par seconde moyennes d'un jeu, sans puis avec boost, et ce qu'on peut en dire.
/// Les trois dernières longues parties de chaque mode ; à défaut, les courtes, pour donner
/// une idée. Une partie compte selon sa durée, jusqu'à vingt minutes.
pub fn compare(v: &[Play], id: &str) -> ([Option<f32>; 2], Proof) {
    let of = |boosted: bool| {
        let all: Vec<(f32, u64)> = v.iter().rev().filter(|p| p.id == id && p.boosted == boosted).filter_map(|p| Some((p.fps?.avg, p.secs))).collect();
        let long: Vec<(f32, u64)> = all.iter().copied().filter(|p| p.1 >= LONG).take(3).collect();
        if long.is_empty() { (all.into_iter().take(3).collect(), false) } else { (long, true) }
    };
    let weight = |p: &(f32, u64)| p.1.min(20 * 60) as f32;
    let mean = |s: &[(f32, u64)]| (!s.is_empty()).then(|| s.iter().map(|p| p.0 * weight(p)).sum::<f32>() / s.iter().map(weight).sum::<f32>());
    // Écart entre la meilleure et la pire partie d'un même mode.
    let range = |s: &[(f32, u64)]| s.iter().map(|p| p.0).fold(0.0, f32::max) - s.iter().map(|p| p.0).fold(f32::MAX, f32::min);
    let ((without, long_without), (with, long_with)) = (of(false), of(true));
    let means = [mean(&without), mean(&with)];
    let proof = match means {
        [Some(a), Some(b)] if long_without && long_with => {
            if range(&without).max(range(&with)) > (a - b).abs().max(2.0) {
                Proof::Mixed
            } else {
                Proof::Solid((b / a - 1.0) * 100.0, without.len(), with.len())
            }
        }
        [Some(_), Some(_)] => Proof::Short { boosted: !long_with },
        _ => Proof::Missing,
    };
    (means, proof)
}

/// Ce que le boost change aux saccades. Un jeu bloqué à 75 images par seconde n'ira pas plus
/// haut : c'est là que le gain se voit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Smooth {
    /// Pas encore de partie assez longue dans ce mode.
    Missing { boosted: bool },
    /// Pas d'écart net.
    Same,
    /// Écart en pour cent, puis saccades par minute, sans et avec boost.
    Solid(f32, [f32; 2]),
}

/// Saccades et minutes surveillées des trois dernières longues parties d'un mode.
fn rates(v: &[Play], id: &str, boosted: bool) -> Vec<(f32, f32)> {
    /// Secondes surveillées pour qu'une partie compte.
    const ENOUGH: u32 = 5 * 60;
    let mine = v.iter().rev().filter(|p| p.id == id && p.boosted == boosted && p.secs >= LONG);
    mine.filter_map(|p| p.fps.filter(|f| f.watched >= ENOUGH).and_then(|f| Some((f.hitches? as f32, f.watched as f32 / 60.0)))).take(3).collect()
}

/// Compare les saccades des trois dernières longues parties de chaque mode. On ne conclut que
/// si l'écart dépasse le hasard, et si aucune partie ne dit le contraire.
pub fn smooth(v: &[Play], id: &str) -> Smooth {
    let (without, with) = (rates(v, id, false), rates(v, id, true));
    if with.is_empty() || without.is_empty() {
        return Smooth::Missing { boosted: with.is_empty() };
    }
    let sum = |s: &[(f32, f32)]| s.iter().fold((0.0, 0.0), |a, x| (a.0 + x.0, a.1 + x.1));
    let ((n1, t1), (n2, t2)) = (sum(&without), sum(&with));
    let (a, b) = (n1 / t1, n2 / t2);
    // Des événements au hasard varient comme la racine de leur nombre.
    let luck = (n1.max(1.0) / (t1 * t1) + n2.max(1.0) / (t2 * t2)).sqrt();
    let ends = |s: &[(f32, f32)]| s.iter().map(|x| x.0 / x.1).fold((f32::MAX, 0f32), |e, r| (e.0.min(r), e.1.max(r)));
    let (e1, e2) = (ends(&without), ends(&with));
    let apart = if a > b { e1.0 > e2.1 } else { e2.0 > e1.1 };
    let gap = (a - b).abs();
    if apart && gap > 0.3 && gap > 2.5 * luck && gap > 0.25 * a.max(b) {
        Smooth::Solid(((b / a.max(0.05) - 1.0) * 100.0).min(999.0), [a, b])
    } else {
        Smooth::Same
    }
}

/// Ce qu'on peut dire d'un écart entre avec et sans boost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// Une des deux valeurs manque.
    Missing,
    /// Pas encore une partie assez longue dans chaque mode.
    Short,
    /// Trop petit, ou les parties d'un même mode varient davantage.
    Even,
    Better,
    Worse,
}

/// Une mesure, sans puis avec boost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Versus {
    pub values: [Option<f32>; 2],
    pub gap: Gap,
}

/// Comparatif d'un jeu : images par seconde, pires moments, saccades par minute, mémoire
/// utilisée, carte graphique au plus chaud.
#[derive(Clone, Debug, PartialEq)]
pub struct Versuses {
    pub lines: [Versus; 5],
    /// Longues parties comptées, sans puis avec boost.
    pub plays: [usize; 2],
}

/// Mêmes règles que `compare` pour chaque mesure : les trois dernières longues parties de
/// chaque mode, à défaut les courtes, sans jamais conclure sur des courtes.
pub fn versus(v: &[Play], id: &str) -> Versuses {
    // `floor` : en dessous, l'écart ne se sent pas.
    let line = |read: &dyn Fn(&Play) -> Option<f32>, floor: &dyn Fn(f32) -> f32, more_is_better: bool| {
        let of = |boosted: bool| {
            let all: Vec<(f32, u64)> = v.iter().rev().filter(|p| p.id == id && p.boosted == boosted).filter_map(|p| Some((read(p)?, p.secs))).collect();
            let long: Vec<(f32, u64)> = all.iter().copied().filter(|p| p.1 >= LONG).take(3).collect();
            let sure = !long.is_empty();
            let kept: Vec<(f32, u64)> = if sure { long } else { all.into_iter().take(3).collect() };
            let weight = |p: &(f32, u64)| p.1.min(20 * 60).max(1) as f32;
            let mean = (!kept.is_empty()).then(|| kept.iter().map(|p| p.0 * weight(p)).sum::<f32>() / kept.iter().map(weight).sum::<f32>());
            let (lo, hi) = kept.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
            (mean, hi - lo, sure)
        };
        let ((a, spread_a, sure_a), (b, spread_b, sure_b)) = (of(false), of(true));
        let gap = match (a, b) {
            (Some(a), Some(b)) if sure_a && sure_b => {
                let d = (b - a).abs();
                if d < floor(a) || spread_a.max(spread_b) > d {
                    Gap::Even
                } else if (b > a) == more_is_better {
                    Gap::Better
                } else {
                    Gap::Worse
                }
            }
            (Some(_), Some(_)) => Gap::Short,
            _ => Gap::Missing,
        };
        Versus { values: [a, b], gap }
    };
    let rate = |boosted| {
        let (n, t) = rates(v, id, boosted).iter().fold((0.0, 0.0), |a, x| (a.0 + x.0, a.1 + x.1));
        (t > 0.0).then(|| n / t)
    };
    let hitches = Versus {
        values: [rate(false), rate(true)],
        gap: match smooth(v, id) {
            Smooth::Missing { .. } => Gap::Missing,
            Smooth::Same => Gap::Even,
            Smooth::Solid(g, _) if g < 0.0 => Gap::Better,
            Smooth::Solid(..) => Gap::Worse,
        },
    };
    let count = |boosted| v.iter().rev().filter(|p| p.id == id && p.boosted == boosted && p.secs >= LONG && p.fps.is_some()).take(3).count();
    Versuses {
        lines: [
            line(&|p| p.fps.map(|f| f.avg), &|a| (a * 0.03).max(2.0), true),
            line(&|p| p.fps.map(|f| f.low), &|a| (a * 0.06).max(3.0), true),
            hitches,
            line(&|p| p.parts[0].map(|m| m.total()), &|_| 0.03, false),
            line(&|p| p.heat, &|_| 2.0, false),
        ],
        plays: [count(false), count(true)],
    }
}

/// Les parties d'un jeu jouées avec un même réglage.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub fps: f32,
    pub plays: usize,
    /// Au moins une partie assez longue pour compter.
    pub long: bool,
    pub setup: Option<Setup>,
    /// Écart entre la meilleure et la pire de ces parties.
    spread: f32,
}

/// Images par seconde de chaque réglage, du meilleur au moins bon. Mêmes règles que
/// `compare` : les trois dernières longues parties, à défaut les courtes.
pub fn groups(v: &[Play], id: &str) -> Vec<Group> {
    let mut names: Vec<String> = vec![];
    let mine: Vec<&Play> = v.iter().rev().filter(|p| p.id == id && p.fps.is_some()).collect();
    for n in mine.iter().filter_map(|p| p.setup_name()) {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    let mut out: Vec<Group> = names
        .into_iter()
        .map(|name| {
            let all: Vec<&&Play> = mine.iter().filter(|p| p.setup_name().as_ref() == Some(&name)).collect();
            let long = all.iter().any(|p| p.secs >= LONG);
            let kept: Vec<(f32, f32)> = all
                .iter()
                .filter(|p| !long || p.secs >= LONG)
                .take(3)
                .map(|p| (p.fps.map_or(0.0, |f| f.avg), p.secs.clamp(1, 20 * 60) as f32))
                .collect();
            let fps = kept.iter().map(|k| k.0 * k.1).sum::<f32>() / kept.iter().map(|k| k.1).sum::<f32>();
            let (lo, hi) = kept.iter().fold((f32::MAX, 0f32), |(a, b), k| (a.min(k.0), b.max(k.0)));
            Group { name, fps, plays: kept.len(), long, setup: all.first().and_then(|p| p.setup), spread: hi - lo }
        })
        .collect();
    out.sort_by(|a, b| b.fps.total_cmp(&a.fps));
    out
}

/// Le meilleur réglage, s'il se détache vraiment : le rang et l'avance en images par
/// seconde sur le suivant, telle qu'on la lit entre les deux barres. Rien si l'écart se perd dans les variations d'une partie à l'autre.
pub fn winner(g: &[Group]) -> Option<(usize, f32)> {
    let long: Vec<(usize, &Group)> = g.iter().enumerate().filter(|x| x.1.long).collect();
    let [(i, a), (_, b), ..] = long[..] else { return None };
    let lead = a.fps - b.fps;
    (lead > a.spread.max(b.spread).max(2.0)).then_some((i, a.fps.round() - b.fps.round()))
}

/// Jeux dont on a des images par seconde, le dernier joué d'abord : identifiant et nom.
pub fn measured(v: &[Play]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for p in v.iter().rev().filter(|p| p.fps.is_some()) {
        if !out.iter().any(|o| o.0 == p.id) {
            out.push((p.id.clone(), p.name.clone()));
        }
    }
    out
}

/// Les dernières parties mesurées d'un jeu, dans l'ordre.
pub fn progress<'a>(v: &'a [Play], id: &str, n: usize) -> Vec<&'a Play> {
    let all: Vec<&Play> = v.iter().filter(|p| p.id == id && p.fps.is_some()).collect();
    all[all.len().saturating_sub(n)..].to_vec()
}

/// Mémoire que ce jeu réserve d'habitude. Les vieilles parties ne la gardaient que dans la
/// phrase du bilan : on l'y retrouve.
pub fn wanted(v: &[Play], id: &str) -> Option<u64> {
    let said = |p: &Play| -> Option<u64> {
        let s = &p.limit.as_ref()?.why;
        let rest = ["en demande ", "en réserve "].iter().find_map(|k| s.split_once(k))?.1;
        let mut w = rest.split_whitespace();
        let n: f64 = w.next()?.replace(',', ".").parse().ok()?;
        w.next()?.starts_with("Go").then_some((n * (1u64 << 30) as f64) as u64)
    };
    v.iter().rev().filter(|p| p.id == id).filter_map(|p| if p.wanted > 0 { Some(p.wanted) } else { said(p) }).take(5).max()
}

/// « 1 h 05 », « 12 min », « 40 s »
pub fn duration(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs} s"),
        60..=3599 => format!("{} min", secs / 60),
        _ => format!("{} h {:02}", secs / 3600, secs / 60 % 60),
    }
}

pub fn self_check() -> bool {
    let d = |y, mo, d| Date { y, mo, d, h: 0, mi: 0 };
    day_number(&d(1970, 1, 1)) == 0
        && day_number(&d(2026, 12, 22)) == 20_809
        && weekday(day_number(&d(2026, 12, 22))) == "mar."
        && duration(3900) == "1 h 05"
        && proofs()
        && ranks()
        && hitches()
        && gaps()
}

fn ranks() -> bool {
    let max = Setup { options: Options::MAX, resolution: None };
    let small = Setup { resolution: Some((1600, 900)), ..max };
    let play = |setup: Option<Setup>, minutes: u64, avg| Play {
        id: "a".into(),
        secs: minutes * 60,
        boosted: setup.is_some(),
        setup,
        fps: Some(Score { avg, low: 1.0, ..Default::default() }),
        ..Default::default()
    };
    let v = [play(None, 12, 48.0), play(Some(max), 15, 55.0), play(Some(small), 10, 70.0), play(Some(max), 9, 54.0), play(Some(max), 1, 90.0)];
    let g = groups(&v, "a");
    let names: Vec<&str> = g.iter().map(|x| x.name.as_str()).collect();
    let sure = names == ["Maximum, 1600 × 900", "Maximum", mot("Sans boost", "No boost")] && matches!(winner(&g), Some((0, l)) if l == 15.0);
    // Deux réglages trop proches, ou un seul : on ne tranche pas.
    let close = winner(&groups(&[play(None, 12, 54.5), play(Some(max), 15, 55.0)], "a")).is_none();
    let alone = winner(&groups(&[play(Some(max), 15, 55.0)], "a")).is_none() && groups(&v, "b").is_empty();
    let old = Play {
        id: "a".into(),
        limit: Some(Limit { why: "Ta mémoire était pleine à 94 %. Le jeu en demande 7,8 Go à lui seul.".into(), ..Default::default() }),
        ..Default::default()
    };
    let read = wanted(&[old.clone()], "a").is_some_and(|w| w >> 27 == 62) && wanted(&[Play { wanted: 5 << 30, ..old }], "a") == Some(5 << 30) && wanted(&v, "a").is_none();
    sure && close && alone && read
}

fn proofs() -> bool {
    let play = |boosted, minutes: u64, avg| Play { id: "a".into(), secs: minutes * 60, boosted, fps: Some(Score { avg, low: 1.0, ..Default::default() }), ..Default::default() };
    let say = |v: &[Play]| compare(v, "a").1;
    // Une longue partie avec, deux courtes très différentes sans : on ne conclut pas.
    let real = [play(true, 62, 54.6), play(false, 3, 57.9), play(false, 5, 42.6), play(true, 1, 59.7)];
    say(&real) == Proof::Short { boosted: false }
        && say(&[play(true, 10, 60.0)]) == Proof::Missing
        && say(&[play(true, 2, 60.0), play(false, 12, 50.0)]) == Proof::Short { boosted: true }
        && matches!(say(&[play(true, 10, 60.0), play(false, 10, 50.0)]), Proof::Solid(g, 1, 1) if (g - 20.0).abs() < 0.1)
        && say(&[play(true, 10, 60.0), play(false, 10, 50.0), play(false, 10, 62.0)]) == Proof::Mixed
        && matches!(say(&[play(true, 10, 60.0), play(false, 10, 50.0), play(false, 10, 52.0)]), Proof::Solid(_, 2, 1))
}

fn hitches() -> bool {
    let play = |boosted, minutes: u32, n| {
        let fps = Some(Score { avg: 70.0, low: 40.0, hitches: Some(n), watched: (minutes - 1) * 60 });
        Play { id: "a".into(), secs: minutes as u64 * 60, boosted, fps, ..Default::default() }
    };
    let say = |v: &[Play]| smooth(v, "a");
    let old = Play { fps: Some(Score { avg: 70.0, low: 40.0, ..Default::default() }), ..play(true, 30, 0) };
    say(&[play(true, 20, 10)]) == Smooth::Missing { boosted: false }
        && say(&[old, play(false, 20, 10)]) == Smooth::Missing { boosted: true }
        && matches!(say(&[play(false, 21, 60), play(true, 21, 20)]), Smooth::Solid(g, [a, b]) if (g + 66.7).abs() < 0.2 && a == 3.0 && b == 1.0)
        // Six contre trois : le hasard suffit à l'expliquer.
        && say(&[play(false, 21, 6), play(true, 21, 3)]) == Smooth::Same
        // Une des parties dit le contraire.
        && say(&[play(false, 21, 90), play(false, 21, 10), play(true, 21, 20)]) == Smooth::Same
        && matches!(say(&[play(false, 21, 20), play(true, 21, 60)]), Smooth::Solid(g, _) if g > 150.0)
}

fn gaps() -> bool {
    let play = |boosted, minutes: u64, avg, low, memory, heat| Play {
        id: "a".into(),
        secs: minutes * 60,
        boosted,
        fps: Some(Score { avg, low, ..Default::default() }),
        heat: Some(heat),
        parts: [Some(Parts { game: memory, ..Default::default() }), None, None],
        ..Default::default()
    };
    let say = |v: &[Play]| versus(v, "a").lines.map(|l| l.gap);
    let two = [play(false, 20, 50.0, 20.0, 0.95, 80.0), play(true, 20, 60.0, 21.0, 0.80, 83.0)];
    // Plus d'images, mais plus chaud ; les saccades n'étaient pas encore comptées.
    say(&two) == [Gap::Better, Gap::Even, Gap::Missing, Gap::Better, Gap::Worse]
        && versus(&two, "a").plays == [1, 1]
        && versus(&two, "a").lines[0].values == [Some(50.0), Some(60.0)]
        && say(&[two[0].clone(), play(true, 3, 60.0, 30.0, 0.5, 70.0)])[0] == Gap::Short
        && say(&two[..1]) == [Gap::Missing; 5]
        // Une des parties avec boost dit le contraire.
        && say(&[two[0].clone(), two[1].clone(), play(true, 20, 47.0, 21.0, 0.80, 83.0)])[0] == Gap::Even
        && say(&[]) == [Gap::Missing; 5]
}
