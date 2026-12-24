//! Compteur affiché par-dessus le jeu, avec les mesures choisies.
//!
//! C'est une fenêtre à part, transparente aux clics. Rien n'est ajouté au jeu, son
//! programme n'est ni ouvert ni lu : on regarde seulement s'il est au premier plan.

use crate::langue::mot;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::theme::{ONEST_500, ONEST_700};
use crate::win::wide;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Mesures que le compteur et la petite fenêtre peuvent montrer, dans l'ordre d'affichage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Measure {
    Fps,
    Heat,
    Memory,
    Cpu,
    Gpu,
}

impl Measure {
    pub const ALL: [Measure; 5] = [Measure::Fps, Measure::Heat, Measure::Memory, Measure::Cpu, Measure::Gpu];

    pub fn name(self) -> &'static str {
        match self {
            Measure::Fps => mot("Images/s", "FPS"),
            Measure::Heat => mot("Température", "Temperature"),
            Measure::Memory => mot("Mémoire", "Memory"),
            Measure::Cpu => mot("Processeur", "Processor"),
            Measure::Gpu => mot("Carte graphique", "Graphics card"),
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

/// Ce que le compteur affiche. Une mesure absente n'a pas de place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub shown: Vec<Shown>,
    pub corner: Corner,
}

#[derive(Default)]
struct Shared {
    reading: Reading,
    pids: Vec<u32>,
}

/// Compteur en marche. Il disparaît quand on le lâche.
pub struct Counter {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
}

impl Counter {
    pub fn start() -> Counter {
        let c = Counter { shared: Default::default(), stop: Default::default() };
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

impl Drop for Counter {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

unsafe fn run(shared: &Mutex<Shared>, stop: &AtomicBool) {
    let class = wide("PleinRegimeCompteur");
    let me = GetModuleHandleW(null());
    let c = WNDCLASSW { lpfnWndProc: Some(DefWindowProcW), hInstance: me, lpszClassName: class.as_ptr(), ..zeroed() };
    RegisterClassW(&c);
    let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    let w = CreateWindowExW(style, class.as_ptr(), null(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), me, null());
    if w.is_null() {
        return;
    }
    let mut drawn: Option<(Reading, RECT)> = None;
    while !stop.load(Ordering::Relaxed) {
        let mut m: MSG = zeroed();
        while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&m);
        }
        let (r, pids) = {
            let s = shared.lock().unwrap_or_else(|e| e.into_inner());
            (s.reading.clone(), s.pids.clone())
        };
        // Seulement par-dessus le jeu : ni sur le Bureau, ni sur une autre appli.
        let front = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(front, &mut pid);
        if r.shown.is_empty() || !pids.contains(&pid) || IsIconic(front) != 0 {
            if drawn.take().is_some() {
                ShowWindow(w, SW_HIDE);
            }
        } else if let Some(screen) = screen_of(front) {
            let now = Some((r.clone(), screen));
            if now.as_ref().map(|d| (&d.0, area(&d.1))) != drawn.as_ref().map(|d| (&d.0, area(&d.1))) {
                let k = ((screen.bottom - screen.top) as f32 / 1080.0).clamp(0.8, 2.5);
                if let Some((px, cw, ch)) = picture(&r, k) {
                    place(w, &px, cw, ch, &r.corner, &screen, (14.0 * k) as i32);
                }
                drawn = now;
            }
            // Un jeu peut repasser devant tout seul : on se remet au-dessus, sans prendre la main.
            SetWindowPos(w, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    DestroyWindow(w);
}

fn area(r: &RECT) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}

unsafe fn screen_of(w: HWND) -> Option<RECT> {
    let mut i: MONITORINFO = zeroed();
    i.cbSize = size_of::<MONITORINFO>() as u32;
    (GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut i) != 0).then_some(i.rcMonitor)
}

unsafe fn place(w: HWND, px: &[u8], cw: i32, ch: i32, corner: &Corner, s: &RECT, gap: i32) {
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
            x: if left { s.left + gap } else { s.right - gap - cw },
            y: if top { s.top + gap } else { s.bottom - gap - ch },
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

/// Texte posé lettre par lettre. Les chiffres ont tous la même largeur : le compteur ne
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
    fn write(&self, px: &mut Canvas, mut x: f32, base: f32, s: &str, color: [f32; 3]) {
        let f = self.font.as_scaled(self.scale);
        for c in s.chars() {
            let mut g = f.scaled_glyph(c);
            let step = self.step(c);
            g.position = point(x + (step - f.h_advance(g.id)) / 2.0, base);
            if let Some(o) = self.font.outline_glyph(g) {
                let b = o.px_bounds();
                o.draw(|gx, gy, k| px.over(b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32, color, k.min(1.0)));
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

/// Dessine le compteur : ses points, sa largeur et sa hauteur.
pub fn picture(r: &Reading, k: f32) -> Option<(Vec<u8>, i32, i32)> {
    const WHITE: [f32; 3] = [245.0, 246.0, 248.0];
    const SOFT: [f32; 3] = [196.0, 199.0, 206.0];
    const ALERT: [f32; 3] = [255.0, 138.0, 122.0];
    let (big, small) = (Pen::new(ONEST_700, 17.0 * k)?, Pen::new(ONEST_500, 13.0 * k)?);
    let part = |s: &Shown| {
        let (unit, word) = match s.what {
            Measure::Fps => ("", mot("images/s", "fps")),
            Measure::Heat => (" °C", ""),
            Measure::Memory => (" %", mot("mémoire", "memory")),
            Measure::Cpu => (" %", mot("processeur", "processor")),
            Measure::Gpu => (" %", mot("graphique", "graphics")),
        };
        (format!("{}{unit}", s.value), word, if s.alert { ALERT } else { WHITE })
    };
    let parts: Vec<(String, &str, [f32; 3])> = r.shown.iter().map(part).collect();
    let (pad, gap, near) = (15.0 * k, 18.0 * k, 5.0 * k);
    let one = |p: &(String, &str, [f32; 3])| big.width(&p.0) + if p.1.is_empty() { 0.0 } else { near + small.width(p.1) };
    let w = (2.0 * pad + parts.iter().map(one).sum::<f32>() + gap * parts.len().saturating_sub(1) as f32).ceil();
    let h = (34.0 * k).round();
    let mut c = Canvas { px: vec![0; (w * h) as usize * 4], w: w as i32, h: h as i32 };
    // Le même verre fumé que les cartes de l'appli, avec son bord clair.
    let radius = h / 2.0;
    for y in 0..c.h {
        for x in 0..c.w {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dx = (radius - fx).max(fx - (w - radius)).max(0.0);
            let d = radius - (dx * dx + (fy - radius).powi(2)).sqrt();
            let inside = (d + 0.5).clamp(0.0, 1.0);
            c.over(x, y, [13.0, 14.0, 18.0], 0.74 * inside);
            let edge = (1.0 - (d - 0.8).abs()).clamp(0.0, 1.0);
            c.over(x, y, [255.0; 3], edge * (0.34 - 0.18 * fy / h));
        }
    }
    // Centré sur la hauteur des chiffres, comme on les voit.
    let digit = big.font.outline_glyph(big.font.glyph_id('0').with_scale(big.scale)).map_or(12.0 * k, |o| o.px_bounds().height());
    let base = (h / 2.0 + digit / 2.0).round();
    let mut x = pad;
    for p in &parts {
        big.write(&mut c, x, base, &p.0, p.2);
        x += big.width(&p.0);
        if !p.1.is_empty() {
            small.write(&mut c, x + near, base, p.1, SOFT);
            x += near + small.width(p.1);
        }
        x += gap;
    }
    Some((c.px, c.w, c.h))
}
