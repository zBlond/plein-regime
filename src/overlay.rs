//! Overlay : les mesures choisies, dans un coin de l'écran.
//!
//! C'est une fenêtre à part, posée au-dessus. Rien n'est ajouté au jeu, son programme n'est
//! ni ouvert ni lu : on regarde seulement s'il est au premier plan. Pendant qu'on joue, la
//! souris passe au travers. Hors du jeu, un clic dessus rouvre l'appli.

use crate::langue::{fixe, mot};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ops::RangeInclusive;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::theme::{LUCIDE, ONEST_500, ONEST_700};
use crate::win::{self, wide};
use crate::{ico, tray};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub const ALL: [Corner; 4] = [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight];

    pub fn name(self) -> &'static str {
        match self {
            Corner::TopLeft => mot("En haut à gauche", "Top left"),
            Corner::TopRight => mot("En haut à droite", "Top right"),
            Corner::BottomLeft => mot("En bas à gauche", "Bottom left"),
            Corner::BottomRight => mot("En bas à droite", "Bottom right"),
        }
    }
}

/// Taille de l'overlay, en pour cent.
pub const SIZES: RangeInclusive<u32> = 100..=200;

/// Échelle du dessin sur un écran haut de `h` : l'overlay y prend toujours la même place.
pub fn scale(h: f32, percent: u32) -> f32 {
    (h / 1080.0).clamp(0.8, 2.5) * percent as f32 / 100.0
}

/// Mesures que l'overlay peut montrer, dans l'ordre d'affichage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Measure {
    Fps,
    Memory,
    Cpu,
    Gpu,
    Heat,
}

impl Measure {
    pub const ALL: [Measure; 5] = [Measure::Fps, Measure::Memory, Measure::Cpu, Measure::Gpu, Measure::Heat];

    pub fn name(self) -> &'static str {
        match self {
            Measure::Fps => mot("Images/s (FPS)", "Frame rate (FPS)"),
            Measure::Heat => mot("Température", "Temperature"),
            Measure::Memory => mot("Mémoire (RAM)", "Memory (RAM)"),
            Measure::Cpu => mot("Processeur (CPU)", "Processor (CPU)"),
            Measure::Gpu => mot("Carte graphique (GPU)", "Graphics card (GPU)"),
        }
    }

    /// En un mot, pour résumer ce qui est choisi.
    pub fn short(self) -> &'static str {
        match self {
            Measure::Fps => fixe("FPS"),
            Measure::Heat => mot("Temp.", "Temp."),
            Measure::Memory => fixe("RAM"),
            Measure::Cpu => fixe("CPU"),
            Measure::Gpu => fixe("GPU"),
        }
    }
}

/// Une mesure affichée. En alerte, son chiffre change de couleur.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub what: Measure,
    pub value: u32,
    pub alert: bool,
}

/// Ce que l'overlay affiche. Une mesure absente n'a pas de place.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub shown: Vec<Shown>,
    pub corner: Corner,
    pub percent: u32,
    /// Opacité du fond, en pour cent.
    pub opacity: u32,
    /// Une mesure par ligne, au lieu de les mettre côte à côte.
    pub stacked: bool,
}

impl Default for Reading {
    fn default() -> Self {
        Reading { shown: vec![], corner: Corner::default(), percent: 100, opacity: OPACITY, stacked: false }
    }
}

/// Fond de départ : assez opaque pour se lire sur un ciel blanc.
pub const OPACITY: u32 = 80;

/// L'appli est réduite en overlay : il se montre partout, plus seulement dans le jeu.
static ASKED: AtomicBool = AtomicBool::new(false);

pub fn ask(on: bool) {
    ASKED.store(on, Ordering::Relaxed);
}
pub fn asked() -> bool {
    ASKED.load(Ordering::Relaxed)
}

#[derive(Default)]
struct Shared {
    reading: Reading,
    pids: Vec<u32>,
}

/// Overlay en marche. Il disparaît quand on le lâche.
pub struct Overlay {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
}

impl Overlay {
    pub fn start() -> Overlay {
        let c = Overlay { shared: Default::default(), stop: Default::default() };
        let (s, stop) = (c.shared.clone(), c.stop.clone());
        std::thread::spawn(move || unsafe { run(&s, &stop) });
        c
    }

    pub fn set(&self, reading: Reading, pids: &[u32]) {
        let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        s.reading = reading;
        s.pids = pids.to_vec();
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Hors du jeu, un clic rouvre l'appli. L'overlay ne prend jamais la main pour autant.
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_LBUTTONUP => {
            tray::order(tray::Order::Open);
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        _ => DefWindowProcW(h, m, w, l),
    }
}

unsafe fn run(shared: &Mutex<Shared>, stop: &AtomicBool) {
    let class = wide("PleinRegimeOverlay");
    let me = GetModuleHandleW(null());
    let c = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: me, hCursor: LoadCursorW(null_mut(), IDC_HAND), lpszClassName: class.as_ptr(), ..zeroed() };
    RegisterClassW(&c);
    let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    let w = CreateWindowExW(style, class.as_ptr(), null(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), me, null());
    if w.is_null() {
        return;
    }
    let mut drawn: Option<(Reading, Spot)> = None;
    // Écran du jeu : en sortant du jeu, l'overlay reste sur le même.
    let mut home: HMONITOR = null_mut();
    while !stop.load(Ordering::Relaxed) {
        let (r, pids) = {
            let s = shared.lock().unwrap_or_else(|e| e.into_inner());
            (s.reading.clone(), s.pids.clone())
        };
        match spot(&pids, &mut home) {
            None => {
                if drawn.take().is_some() {
                    ShowWindow(w, SW_HIDE);
                }
            }
            // En jeu, rien à montrer tant qu'aucune mesure n'est arrivée.
            Some(s) if !s.free && r.shown.is_empty() => {
                if drawn.take().is_some() {
                    ShowWindow(w, SW_HIDE);
                }
            }
            Some(s) => {
                let now = Some((r.clone(), s));
                if now != drawn {
                    let k = scale(s.height, r.percent);
                    if let Some((px, cw, ch)) = picture(&r, k, s.free) {
                        // La souris traverse l'overlay pendant qu'on joue : jamais de clic perdu.
                        SetWindowLongPtrW(w, GWL_EXSTYLE, if s.free { style & !WS_EX_TRANSPARENT } else { style } as isize);
                        place(w, &px, cw, ch, &r.corner, &s, (14.0 * k) as i32);
                    }
                    drawn = now;
                }
                // Un jeu peut repasser devant tout seul : on se remet au-dessus, sans prendre la main.
                SetWindowPos(w, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
        }
        // Un clic est entendu tout de suite ; le reste, un tour de temps en temps.
        let next = Instant::now() + Duration::from_millis(400);
        loop {
            let mut m: MSG = zeroed();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&m);
            }
            let left = next.saturating_duration_since(Instant::now()).as_millis() as u32;
            if left == 0 {
                break;
            }
            MsgWaitForMultipleObjects(0, null(), 0, left, QS_ALLINPUT);
        }
    }
    DestroyWindow(w);
}

/// Où poser l'overlay : bords à respecter, hauteur de l'écran, et s'il se clique.
#[derive(Clone, Copy, PartialEq)]
struct Spot {
    area: [i32; 4],
    height: f32,
    free: bool,
}

/// Par-dessus le jeu, ou n'importe où quand l'appli est réduite. Jamais quand sa grande
/// fenêtre est ouverte : elle dit déjà tout.
unsafe fn spot(pids: &[u32], home: &mut HMONITOR) -> Option<Spot> {
    let front = GetForegroundWindow();
    let mut pid = 0;
    GetWindowThreadProcessId(front, &mut pid);
    let info = |m: HMONITOR| {
        let mut i: MONITORINFO = zeroed();
        i.cbSize = size_of::<MONITORINFO>() as u32;
        (GetMonitorInfoW(m, &mut i) != 0).then_some(i)
    };
    let mine = |i: &MONITORINFO, free: bool| {
        let height = (i.rcMonitor.bottom - i.rcMonitor.top) as f32;
        let mut area = edges(if free { &i.rcWork } else { &i.rcMonitor });
        if free {
            // Sous la barre de titre des fenêtres agrandies : leurs boutons restent libres.
            area[1] += (32.0 * height / 1080.0) as i32;
        }
        Some(Spot { area, height, free })
    };
    if pids.contains(&pid) && IsIconic(front) == 0 {
        *home = MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST);
        return mine(&info(*home)?, false);
    }
    if win::open(crate::ui::TITRE) {
        return None;
    }
    // Certains jeux s'affichent sous le nom d'un autre programme : tout ce qui remplit
    // l'écran est traité comme un jeu.
    let there = MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST);
    if let Some(i) = info(there).filter(|i| fills(front, &i.rcMonitor)) {
        return mine(&i, false);
    }
    let i = info(*home).or_else(|| info(MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)))?;
    mine(&i, true)
}

/// Cette fenêtre remplit-elle l'écran ? Le Bureau, lui, ne compte pas.
unsafe fn fills(w: HWND, screen: &RECT) -> bool {
    let mut name = [0u16; 32];
    let n = GetClassNameW(w, name.as_mut_ptr(), name.len() as i32).max(0) as usize;
    let mut r: RECT = zeroed();
    let desk = matches!(String::from_utf16_lossy(&name[..n]).as_str(), "" | "Progman" | "WorkerW" | "Shell_TrayWnd");
    !desk && GetWindowRect(w, &mut r) != 0 && r.left <= screen.left && r.top <= screen.top && r.right >= screen.right && r.bottom >= screen.bottom && IsZoomed(w) == 0
}

fn edges(r: &RECT) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}

unsafe fn place(w: HWND, px: &[u8], cw: i32, ch: i32, corner: &Corner, s: &Spot, gap: i32) {
    let screen = GetDC(null_mut());
    let d = CreateCompatibleDC(screen);
    let mut bi: BITMAPINFO = zeroed();
    bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = cw;
    bi.bmiHeader.biHeight = -ch;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut c_void = null_mut();
    let b = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if !b.is_null() && !bits.is_null() {
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
        let old = SelectObject(d, b);
        let left = matches!(corner, Corner::TopLeft | Corner::BottomLeft);
        let top = matches!(corner, Corner::TopLeft | Corner::TopRight);
        let at = POINT {
            x: if left { s.area[0] + gap } else { s.area[2] - gap - cw },
            y: if top { s.area[1] + gap } else { s.area[3] - gap - ch },
        };
        let (size, from) = (SIZE { cx: cw, cy: ch }, POINT { x: 0, y: 0 });
        let mix = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        UpdateLayeredWindow(w, screen, &at, &size, d, &from, 0, &mix, ULW_ALPHA);
        SelectObject(d, old);
    }
    if !b.is_null() {
        DeleteObject(b);
    }
    DeleteDC(d);
    ReleaseDC(null_mut(), screen);
}

/// Texte posé lettre par lettre. Les chiffres ont tous la même largeur : l'overlay ne
/// tremble pas quand un nombre change.
struct Pen<'a> {
    font: FontRef<'a>,
    scale: PxScale,
}

impl<'a> Pen<'a> {
    fn new(bytes: &'a [u8], size: f32) -> Option<Pen<'a>> {
        let font = FontRef::try_from_slice(bytes).ok()?;
        let scale = PxScale::from(size * font.height_unscaled() / font.units_per_em()?);
        Some(Pen { font, scale })
    }
    fn step(&self, c: char) -> f32 {
        let f = self.font.as_scaled(self.scale);
        let w = |c| f.h_advance(f.glyph_id(c));
        if c.is_ascii_digit() { ('0'..='9').map(w).fold(0.0, f32::max) } else { w(c) }
    }
    fn width(&self, s: &str) -> f32 {
        s.chars().map(|c| self.step(c)).sum()
    }
    fn write(&self, px: &mut Canvas, mut x: f32, base: f32, s: &str, color: [f32; 3], alpha: f32) {
        let f = self.font.as_scaled(self.scale);
        for c in s.chars() {
            let mut g = f.scaled_glyph(c);
            let step = self.step(c);
            g.position = point(x + (step - f.h_advance(g.id)) / 2.0, base);
            if let Some(o) = self.font.outline_glyph(g) {
                let b = o.px_bounds();
                o.draw(|gx, gy, k| px.over(b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32, color, k.min(1.0) * alpha));
            }
            x += step;
        }
    }
}

/// Image en bleu, vert, rouge, opacité, déjà multipliés comme Windows les veut.
struct Canvas {
    px: Vec<u8>,
    w: i32,
    h: i32,
}

impl Canvas {
    fn over(&mut self, x: i32, y: i32, c: [f32; 3], a: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a <= 0.0 {
            return;
        }
        let i = ((y * self.w + x) * 4) as usize;
        for (k, v) in [c[2], c[1], c[0], 255.0].into_iter().enumerate() {
            let p = &mut self.px[i + k];
            *p = (*p as f32 * (1.0 - a) + v * a).round().min(255.0) as u8;
        }
    }
}

/// Mesures par ligne : trois tiennent sur une seule, au-delà il y en a deux, la première
/// étant la plus remplie.
fn per_line(n: usize) -> usize {
    if n > 3 { n.div_ceil(2) } else { n.max(1) }
}

/// Dessine l'overlay : ses points, sa largeur et sa hauteur. `free` : hors du jeu, il se
/// termine par le bouton qui rouvre l'appli.
pub fn picture(r: &Reading, k: f32, free: bool) -> Option<(Vec<u8>, i32, i32)> {
    const WHITE: [f32; 3] = [245.0, 246.0, 248.0];
    const SOFT: [f32; 3] = [196.0, 199.0, 206.0];
    const ALERT: [f32; 3] = [255.0, 138.0, 122.0];
    let (big, small) = (Pen::new(ONEST_700, 17.0 * k)?, Pen::new(ONEST_500, 13.0 * k)?);
    // Des abréviations, pour couvrir le moins possible le jeu. Les réglages les expliquent.
    let part = |s: &Shown| {
        let (unit, word) = match s.what {
            Measure::Fps => ("", "FPS"),
            Measure::Heat => (" °C", ""),
            Measure::Memory => (" %", "RAM"),
            Measure::Cpu => (" %", "CPU"),
            Measure::Gpu => (" %", "GPU"),
        };
        (format!("{}{unit}", s.value), word, if s.alert { ALERT } else { WHITE })
    };
    let mut parts: Vec<(String, &str, [f32; 3])> = r.shown.iter().map(part).collect();
    if parts.is_empty() {
        parts.push((crate::ui::TITRE.into(), "", WHITE));
    }
    let (pad, gap, near) = (15.0 * k, 18.0 * k, 5.0 * k);
    let one = |p: &(String, &str, [f32; 3])| big.width(&p.0) + if p.1.is_empty() { 0.0 } else { near + small.width(p.1) };
    // Sur deux lignes, les mesures sont rangées en colonnes.
    let (row, step) = ((34.0 * k).round(), (23.0 * k).round());
    let per = if r.stacked { 1 } else { per_line(parts.len()) };
    let h = row + step * (parts.len().div_ceil(per) - 1) as f32;
    let columns: Vec<f32> = (0..per).map(|c| parts.iter().skip(c).step_by(per).map(one).fold(0.0, f32::max)).collect();
    let button = if free { row - 2.0 * k } else { 0.0 };
    let w = (2.0 * pad + columns.iter().sum::<f32>() + gap * (per - 1) as f32 + button).ceil();
    let mut c = Canvas { px: vec![0; (w * h) as usize * 4], w: w as i32, h: h as i32 };
    // Le même verre fumé que les cartes de l'appli, avec son bord clair. Assez opaque pour
    // que l'alerte se lise encore sur un ciel blanc.
    let radius = row / 2.0;
    let solid = r.opacity.min(100) as f32 / 100.0;
    for y in 0..c.h {
        for x in 0..c.w {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dx = (radius - fx).max(fx - (w - radius)).max(0.0);
            let dy = (radius - fy).max(fy - (h - radius)).max(0.0);
            let d = if dx > 0.0 && dy > 0.0 { radius - (dx * dx + dy * dy).sqrt() } else { fx.min(w - fx).min(fy).min(h - fy) };
            let inside = (d + 0.5).clamp(0.0, 1.0);
            c.over(x, y, [13.0, 14.0, 18.0], solid * inside);
            let edge = (1.0 - (d - 0.8).abs()).clamp(0.0, 1.0);
            // Sans fond, plus de bord non plus.
            c.over(x, y, [255.0; 3], edge * (0.34 - 0.18 * fy / h) * (solid / 0.4).min(1.0));
        }
    }
    // Centré sur la hauteur des chiffres, comme on les voit.
    let digit = big.font.outline_glyph(big.font.glyph_id('0').with_scale(big.scale)).map_or(12.0 * k, |o| o.px_bounds().height());
    let first = (row / 2.0 + digit / 2.0).round();
    for (i, p) in parts.iter().enumerate() {
        let (line, column) = (i / per, i % per);
        let x = pad + columns[..column].iter().sum::<f32>() + gap * column as f32;
        let base = first + step * line as f32;
        let after = x + big.width(&p.0) + near;
        // Un fond clair ou absent : une ombre détache les lettres du jeu.
        let shade = (1.0 - solid / 0.7).clamp(0.0, 1.0);
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (1.0, 1.5)].iter().filter(|_| shade > 0.0) {
            big.write(&mut c, x + dx * k, base + dy * k, &p.0, [0.0; 3], 0.55 * shade);
            small.write(&mut c, after + dx * k, base + dy * k, p.1, [0.0; 3], 0.55 * shade);
        }
        big.write(&mut c, x, base, &p.0, p.2, 1.0);
        small.write(&mut c, after, base, p.1, std::array::from_fn(|i| SOFT[i] + (WHITE[i] - SOFT[i]) * shade), 1.0);
    }
    if free {
        // Un trait fin, puis l'icône « agrandir » au milieu de l'arrondi.
        let line = (w - button - 6.0 * k).round() as i32;
        for y in (9.0 * k) as i32..(h - 9.0 * k) as i32 {
            (0..(k.round() as i32).max(1)).for_each(|n| c.over(line + n, y, [255.0; 3], 0.22));
        }
        let icon = FontRef::try_from_slice(LUCIDE).ok()?;
        let g = icon.glyph_id(ico::MAXIMIZE_2.chars().next()?).with_scale(15.0 * k * icon.height_unscaled() / icon.units_per_em()?);
        if let Some(o) = icon.outline_glyph(g) {
            let b = o.px_bounds();
            let at = [(w - button / 2.0 - 4.0 * k - b.width() / 2.0).round() as i32, ((h - b.height()) / 2.0).round() as i32];
            o.draw(|gx, gy, a| c.over(at[0] + gx as i32, at[1] + gy as i32, WHITE, a.min(1.0)));
        }
    }
    Some((c.px, c.w, c.h))
}
