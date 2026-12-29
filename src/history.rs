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
    /// Faux pour une partie jouée sans boost.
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

/// Secondes passées devant le jeu. Resté ouvert derrière une autre fenêtre, il ne dit rien du
/// boost : deux heures d'absence ne font pas une longue partie.
pub fn front(p: &Play) -> u64 {
    let seen = |t: &Trace| t.away.iter().filter(|a| **a == 0).count() as u64 * t.step as u64;
    p.trace.as_ref().filter(|t| t.sound()).map_or(p.secs, |t| seen(t).min(p.secs))
}

/// Parties regardées dans chaque mode, les plus récentes d'abord.
const KEPT: usize = 10;

/// Moyenne de quelques valeurs.
fn mean(s: &[f32]) -> f32 {
    s.iter().sum::<f32>() / s.len().max(1) as f32
}

/// L'écart entre deux séries de parties dépasse-t-il ce que donne le hasard d'une partie à
/// l'autre ? Il en faut deux dans chaque mode : une seule ne dit pas combien elles varient.
fn proven(a: &[f32], b: &[f32]) -> bool {
    if a.len() < 2 || b.len() < 2 {
        return false;
    }
    let squares = |s: &[f32]| s.iter().map(|x| (x - mean(s)).powi(2)).sum::<f32>();
    let free = (a.len() + b.len() - 2) as f32;
    // Deux parties presque égales par chance ne font pas une mesure parfaite.
    let spread = ((squares(a) + squares(b)) / free).sqrt().max(0.01 * mean(a).abs());
    let error = spread * (1.0 / a.len() as f32 + 1.0 / b.len() as f32).sqrt();
    // Proche de la loi de Student à 95 % : 4,3 avec deux parties de chaque, 2,3 avec dix.
    (mean(a) - mean(b)).abs() > (2.0 + 4.6 / free) * error
}

/// Saccades et minutes surveillées des dernières longues parties d'un mode.
fn rates(v: &[Play], id: &str, boosted: bool) -> Vec<(f32, f32)> {
    /// Secondes surveillées pour qu'une partie compte.
    const ENOUGH: u32 = 5 * 60;
    let mine = v.iter().rev().filter(|p| p.id == id && p.boosted == boosted && front(p) >= LONG);
    mine.filter_map(|p| p.fps.filter(|f| f.watched >= ENOUGH).and_then(|f| Some((f.hitches? as f32, f.watched as f32 / 60.0)))).take(KEPT).collect()
}

/// Ce que le boost change aux saccades. Un jeu bloqué à 75 images par seconde n'ira pas plus
/// haut : c'est là que le gain se voit.
fn hitches(v: &[Play], id: &str) -> Versus {
    let (without, with) = (rates(v, id, false), rates(v, id, true));
    let sum = |s: &[(f32, f32)]| s.iter().fold((0.0, 0.0), |a, x| (a.0 + x.0, a.1 + x.1));
    let ((n1, t1), (n2, t2)) = (sum(&without), sum(&with));
    let rate = |n: f32, t: f32| (t > 0.0).then(|| n / t);
    let values = [rate(n1, t1), rate(n2, t2)];
    let [Some(a), Some(b)] = values else { return Versus { values, gap: Gap::Missing } };
    // Des événements au hasard varient comme la racine de leur nombre.
    let luck = (n1.max(1.0) / (t1 * t1) + n2.max(1.0) / (t2 * t2)).sqrt();
    let each = |s: &[(f32, f32)]| s.iter().map(|x| x.0 / x.1).collect::<Vec<f32>>();
    let d = (a - b).abs();
    let gap = if d <= 0.3 || d <= 0.25 * a.max(b) || d <= 2.5 * luck {
        Gap::Even
    } else if !proven(&each(&without), &each(&with)) {
        Gap::Unsure
    } else if b < a {
        Gap::Better
    } else {
        Gap::Worse
    };
    Versus { values, gap }
}

/// Ce qu'on peut dire d'un écart entre avec et sans boost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// Une des deux valeurs manque.
    Missing,
    /// Trop petit pour se sentir.
    Even,
    /// Il y en a un, mais trop peu de parties, ou des parties trop différentes, pour en être sûr.
    Unsure,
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

/// Les dernières longues parties de chaque mode ; à défaut les courtes, pour donner une idée,
/// sans jamais conclure dessus. Une partie compte selon sa durée, jusqu'à vingt minutes.
pub fn versus(v: &[Play], id: &str) -> Versuses {
    // `floor` : en dessous, l'écart ne se sent pas.
    let line = |read: &dyn Fn(&Play) -> Option<f32>, floor: &dyn Fn(f32) -> f32, more_is_better: bool| {
        let of = |boosted: bool| {
            let all: Vec<(f32, u64)> = v.iter().rev().filter(|p| p.id == id && p.boosted == boosted).filter_map(|p| Some((read(p)?, front(p)))).collect();
            let long: Vec<(f32, u64)> = all.iter().copied().filter(|p| p.1 >= LONG).take(KEPT).collect();
            let sure = !long.is_empty();
            let kept: Vec<(f32, u64)> = if sure { long } else { all.into_iter().take(3).collect() };
            let weight = |p: &(f32, u64)| p.1.min(20 * 60).max(1) as f32;
            let value = (!kept.is_empty()).then(|| kept.iter().map(|p| p.0 * weight(p)).sum::<f32>() / kept.iter().map(weight).sum::<f32>());
            (value, kept.iter().map(|p| p.0).collect::<Vec<f32>>(), sure)
        };
        let ((a, each_a, sure_a), (b, each_b, sure_b)) = (of(false), of(true));
        let gap = match (a, b) {
            (Some(a), Some(b)) if (b - a).abs() < floor(a) => Gap::Even,
            (Some(a), Some(b)) => match sure_a && sure_b && proven(&each_a, &each_b) {
                false => Gap::Unsure,
                true if (b > a) == more_is_better => Gap::Better,
                true => Gap::Worse,
            },
            _ => Gap::Missing,
        };
        Versus { values: [a, b], gap }
    };
    let count = |boosted| v.iter().rev().filter(|p| p.id == id && p.boosted == boosted && front(p) >= LONG && p.fps.is_some()).take(KEPT).count();
    Versuses {
        lines: [
            line(&|p| p.fps.map(|f| f.avg), &|a| (a * 0.03).max(2.0), true),
            line(&|p| p.fps.map(|f| f.low), &|a| (a * 0.06).max(3.0), true),
            hitches(v, id),
            line(&|p| p.parts[0].map(|m| m.total()), &|_| 0.03, false),
            line(&|p| p.heat, &|_| 2.0, false),
        ],
        plays: [count(false), count(true)],
    }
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
    // Moins d'une minute devant le jeu : un menu, pas une partie.
    let all: Vec<&Play> = v.iter().filter(|p| p.id == id && p.fps.is_some() && front(p) >= 60).collect();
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
        && reserved()
        && stutters()
        && gaps()
}

fn reserved() -> bool {
    let old = Play {
        id: "a".into(),
        limit: Some(Limit { why: "Ta mémoire était pleine à 94 %. Le jeu en demande 7,8 Go à lui seul.".into(), ..Default::default() }),
        ..Default::default()
    };
    wanted(&[old.clone()], "a").is_some_and(|w| w >> 27 == 62) && wanted(&[Play { wanted: 5 << 30, ..old }], "a") == Some(5 << 30) && wanted(&[], "a").is_none()
}

fn stutters() -> bool {
    let play = |boosted, minutes: u32, n| {
        let fps = Some(Score { avg: 70.0, low: 40.0, hitches: Some(n), watched: (minutes - 1) * 60 });
        Play { id: "a".into(), secs: minutes as u64 * 60, boosted, fps, ..Default::default() }
    };
    let say = |v: &[Play]| hitches(v, "a").gap;
    let old = Play { fps: Some(Score { avg: 70.0, low: 40.0, ..Default::default() }), ..play(true, 30, 0) };
    say(&[play(true, 20, 10)]) == Gap::Missing
        && say(&[old, play(false, 20, 10)]) == Gap::Missing
        // Une partie de chaque : un écart, pas une preuve.
        && say(&[play(false, 21, 60), play(true, 21, 20)]) == Gap::Unsure
        && say(&[play(false, 21, 60), play(false, 21, 64), play(true, 21, 20), play(true, 21, 23)]) == Gap::Better
        && say(&[play(false, 21, 20), play(false, 21, 23), play(true, 21, 60), play(true, 21, 64)]) == Gap::Worse
        // Six contre trois : le hasard suffit à l'expliquer.
        && say(&[play(false, 21, 6), play(true, 21, 3)]) == Gap::Even
        // Une des parties dit le contraire.
        && say(&[play(false, 21, 90), play(false, 21, 10), play(true, 21, 20), play(true, 21, 22)]) == Gap::Unsure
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
    let one = [play(false, 20, 50.0, 20.0, 0.95, 80.0), play(true, 20, 60.0, 21.0, 0.80, 83.0)];
    let four = [one[0].clone(), play(false, 20, 51.0, 20.0, 0.94, 80.0), one[1].clone(), play(true, 20, 61.0, 21.0, 0.81, 84.0)];
    // Plus d'images, mais plus chaud ; les saccades n'étaient pas encore comptées.
    say(&four) == [Gap::Better, Gap::Even, Gap::Missing, Gap::Better, Gap::Worse]
        && say(&one) == [Gap::Unsure, Gap::Even, Gap::Missing, Gap::Unsure, Gap::Unsure]
        && versus(&one, "a").plays == [1, 1]
        && versus(&one, "a").lines[0].values == [Some(50.0), Some(60.0)]
        && say(&[one[0].clone(), play(true, 3, 60.0, 30.0, 0.5, 70.0)])[0] == Gap::Unsure
        && say(&one[..1]) == [Gap::Missing; 5]
        // Une des parties avec boost dit le contraire.
        && say(&[one[0].clone(), four[1].clone(), one[1].clone(), play(true, 20, 47.0, 21.0, 0.80, 83.0)])[0] == Gap::Unsure
        // Des parties qui varient beaucoup finissent par le montrer si l'écart est grand.
        && say(&[128.0, 147.0, 196.0, 163.0, 170.0, 100.0, 95.0, 110.0, 104.0].iter().enumerate().map(|(i, f)| play(i < 5, 20, *f, 30.0, 0.8, 70.0)).collect::<Vec<_>>())[0] == Gap::Better
        && say(&[]) == [Gap::Missing; 5]
        // Deux heures de jeu, dont dix secondes au premier plan : pas une longue partie.
        && versus(&[one[1].clone(), Play { trace: Some(Trace { step: 60, fps: vec![30; 120], low: vec![20; 120], heat: vec![60; 120], memory: vec![80; 120], hitches: vec![0; 120], away: [vec![0; 1], vec![1; 119]].concat() }), ..play(false, 120, 30.0, 20.0, 0.8, 70.0) }], "a").plays == [0, 1]
}
