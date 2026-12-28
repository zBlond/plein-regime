//! Déroulé d'une partie : images par seconde, mémoire, température et saccades au fil du
//! temps, assez court pour être gardé avec l'historique.

use serde::{Deserialize, Serialize};

/// Tranches gardées au plus. Une partie plus longue a des tranches plus larges.
const MAX: usize = 120;
/// Largeur de départ d'une tranche, en secondes.
const STEP: u32 = 10;

/// Tranches égales, toutes les listes ont la même longueur. Zéro : pas de mesure.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trace {
    pub step: u32,
    pub fps: Vec<u16>,
    /// Images par seconde au plus bas de la tranche.
    pub low: Vec<u16>,
    /// Mémoire du PC, en pour cent, au plus haut.
    pub memory: Vec<u8>,
    pub heat: Vec<u8>,
    pub hitches: Vec<u16>,
    /// 1 quand le jeu était derrière une autre fenêtre.
    pub away: Vec<u8>,
}

impl Trace {
    pub fn len(&self) -> usize {
        self.fps.len()
    }
    pub fn is_empty(&self) -> bool {
        self.fps.is_empty()
    }

    /// Un fichier abîmé ne doit pas faire planter l'affichage.
    pub fn sound(&self) -> bool {
        let n = self.len();
        self.step > 0 && n >= 3 && [self.low.len(), self.memory.len(), self.heat.len(), self.hitches.len(), self.away.len()].iter().all(|l| *l == n)
    }

    /// Le plus gros creux, s'il y en a un vrai : bien en dessous de l'habitude de la partie.
    /// Ni la première minute, ni la dernière tranche, ni les moments hors du jeu ne comptent.
    pub fn dip(&self) -> Option<usize> {
        let first = 60_u32.div_ceil(self.step.max(1)) as usize;
        let mut usual: Vec<u16> = (0..self.len()).filter(|i| self.fps[*i] > 0).map(|i| self.fps[i]).collect();
        usual.sort_unstable();
        let usual = *usual.get(usual.len() / 2)? as f32;
        let near = |i: usize| self.away[i] > 0 || (i > 0 && self.away[i - 1] > 0) || self.away.get(i + 1).is_some_and(|a| *a > 0);
        (first..self.len().saturating_sub(1)).filter(|i| self.low[*i] > 0 && !near(*i)).min_by_key(|i| self.low[*i]).filter(|i| (self.low[*i] as f32) < usual * 0.7)
    }

    /// Saccades par minute quand la mémoire déborde, puis quand elle a de la place. Rien si
    /// l'écart ne prouve rien. La première minute charge le jeu : elle ne compte pas.
    pub fn choked(&self) -> Option<(f32, f32)> {
        const FULL: u8 = 95;
        const CALM: u8 = 90;
        let first = 60_u32.div_ceil(self.step.max(1)) as usize;
        let rate = |keep: &dyn Fn(u8) -> bool| {
            let l: Vec<u32> = (first..self.len()).filter(|i| self.fps[*i] > 0 && self.away[*i] == 0 && self.away[*i - 1] == 0 && keep(self.memory[*i])).map(|i| self.hitches[i] as u32).collect();
            let secs = l.len() as u32 * self.step;
            (secs >= 120).then(|| (l.iter().sum::<u32>(), secs as f32 / 60.0))
        };
        let (full, calm) = (rate(&|m| m >= FULL)?, rate(&|m| m < CALM)?);
        let (a, b) = (full.0 as f32 / full.1, calm.0 as f32 / calm.1);
        (full.0 >= 5 && a > 1.8 * b).then_some((a, b))
    }

    /// Mémoire du PC pendant la partie, de 0 à 1 : moyenne des tranches jouées.
    pub fn mean_memory(&self) -> f32 {
        let l: Vec<f32> = (0..self.len()).filter(|i| self.away[*i] == 0).map(|i| self.memory[i] as f32 / 100.0).collect();
        l.iter().sum::<f32>() / l.len().max(1) as f32
    }
}

#[derive(Default)]
struct Slice {
    secs: f32,
    fps: f32,
    /// Secondes où l'on avait des images par seconde.
    seen: f32,
    low: f32,
    memory: f32,
    heat: f32,
    hitches: u32,
    away: f32,
}

/// Remplit le déroulé pendant la partie.
#[derive(Default)]
pub struct Recorder {
    t: Trace,
    now: Slice,
}

/// Ce qu'on a mesuré pendant les dernières secondes.
#[derive(Clone, Copy, Default)]
pub struct Moment {
    pub secs: f32,
    pub fps: Option<f32>,
    /// Mémoire utilisée, de 0 à 1.
    pub memory: f32,
    pub heat: Option<f32>,
    /// Saccades nouvelles.
    pub hitches: u32,
    pub away: bool,
}

impl Recorder {
    pub fn add(&mut self, m: Moment) {
        if self.t.step == 0 {
            self.t.step = STEP;
        }
        let s = &mut self.now;
        s.secs += m.secs;
        if m.away {
            s.away += m.secs;
        } else if let Some(f) = m.fps.filter(|f| *f > 0.0) {
            s.fps += f * m.secs;
            s.seen += m.secs;
            s.low = if s.low > 0.0 { s.low.min(f) } else { f };
        }
        s.memory = s.memory.max(m.memory);
        s.heat = s.heat.max(m.heat.unwrap_or(0.0));
        s.hitches += m.hitches;
        if s.secs >= self.t.step as f32 {
            self.close();
        }
    }

    fn close(&mut self) {
        let s = std::mem::take(&mut self.now);
        let t = &mut self.t;
        t.fps.push(if s.seen > 0.0 { (s.fps / s.seen).round() as u16 } else { 0 });
        t.low.push(s.low.round() as u16);
        t.memory.push((s.memory * 100.0).round().min(100.0) as u8);
        t.heat.push(s.heat.round().min(250.0) as u8);
        t.hitches.push(s.hitches.min(u16::MAX as u32) as u16);
        t.away.push((s.away > s.secs / 2.0) as u8);
        if t.fps.len() >= MAX {
            self.halve();
        }
    }

    /// Deux tranches en font une.
    fn halve(&mut self) {
        let t = &mut self.t;
        let mean = |a: u16, b: u16| match (a, b) {
            (0, x) | (x, 0) => x,
            (a, b) => ((a as u32 + b as u32) / 2) as u16,
        };
        let least = |a: u16, b: u16| if a == 0 || b == 0 { a.max(b) } else { a.min(b) };
        fn pairs<T: Copy>(v: &mut Vec<T>, f: impl Fn(T, T) -> T) {
            *v = v.chunks(2).map(|c| if c.len() == 2 { f(c[0], c[1]) } else { c[0] }).collect();
        }
        pairs(&mut t.fps, mean);
        pairs(&mut t.low, least);
        pairs(&mut t.memory, u8::max);
        pairs(&mut t.heat, u8::max);
        pairs(&mut t.hitches, u16::saturating_add);
        pairs(&mut t.away, u8::min);
        t.step *= 2;
    }

    /// Le déroulé complet, et on repart de zéro. Rien si la partie a été trop courte.
    pub fn finish(&mut self) -> Option<Trace> {
        if self.t.step > 0 && self.now.secs > self.t.step as f32 / 3.0 {
            self.close();
        }
        let t = std::mem::take(self).t;
        t.sound().then_some(t)
    }
}

pub fn self_check() -> bool {
    // 74 minutes à 70 images par seconde, un creux à 30 à la 40e, dix minutes hors du jeu.
    let mut r = Recorder::default();
    for i in 0..2220u32 {
        let secs = i * 2;
        let away = (600..1200).contains(&secs);
        let fps = if (2400..2412).contains(&secs) { 30.0 } else { 70.0 };
        r.add(Moment { secs: 2.0, fps: Some(if away { 8.0 } else { fps }), memory: 0.9, heat: Some(60.0), hitches: (secs == 2400) as u32, away });
    }
    let Some(t) = r.finish() else { return false };
    let dip = t.dip().is_some_and(|i| (i as u32 * t.step) <= 2412 && (i as u32 + 1) * t.step > 2400 && t.low[i] == 30);
    let time = (t.len() as u32 * t.step).abs_diff(4440) <= t.step;
    let away = t.away.iter().filter(|a| **a > 0).count() as u32 * t.step;
    let calm = {
        let mut r = Recorder::default();
        (0..200).for_each(|_| r.add(Moment { secs: 2.0, fps: Some(60.0), memory: 0.5, ..Default::default() }));
        r.finish().is_some_and(|t| t.dip().is_none() && t.step == 10 && t.len() == 40)
    };
    // 3 saccades par minute quand tout va bien, 12 quand la mémoire déborde.
    let choked = |bad: u16| {
        let n = 40;
        let memory: Vec<u8> = (0..n).map(|i| if i % 2 == 0 { 97 } else { 84 }).collect();
        let hitches = memory.iter().map(|m| if *m > 90 { bad } else { 1 }).collect();
        Trace { step: 20, fps: vec![45; n], low: vec![20; n], heat: vec![60; n], away: vec![0; n], memory, hitches }.choked()
    };
    choked(4) == Some((12.0, 3.0)) && choked(1).is_none() && t.len() < MAX && dip && time && (540..=660).contains(&away) && t.hitches.iter().sum::<u16>() == 1 && calm && Recorder::default().finish().is_none()
}
