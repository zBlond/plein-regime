//! Minecraft en plein écran sans bordure.
//!
//! Avec F11, Minecraft prend l'écran pour lui seul : Windows ne montre alors plus rien
//! par-dessus, overlay compris, et la plupart des versions n'ont pas d'autre plein écran.
//! Pendant que sa fenêtre est devant, l'appli prend F11 à sa place : elle retire la bordure et
//! étend la fenêtre à tout l'écran. Le programme du jeu n'est ni ouvert ni lu : c'est Windows
//! qui déplace la fenêtre, comme à la souris.

use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::config::log;
use crate::games::Game;

/// Fenêtres de Minecraft, selon sa version. Son lanceur, en Java lui aussi, a une autre sorte
/// de fenêtre : il garde la sienne.
const KINDS: [&str; 3] = ["GLFW30", "LWJGL", "SDL_app"];
const KEY: i32 = 11;

/// Les jeux en Java n'ont pas d'anticheat, et pas de plein écran sans bordure.
pub fn concerns(g: &Game) -> bool {
    !g.protected && g.processes.iter().any(|p| p.eq_ignore_ascii_case("javaw.exe"))
}

/// En marche pendant la partie. Lâché, il rend F11 au jeu et sa bordure à la fenêtre.
pub struct Frame {
    pids: Arc<Mutex<Vec<u32>>>,
    stop: Arc<AtomicBool>,
}

impl Frame {
    pub fn start() -> Frame {
        let f = Frame { pids: Default::default(), stop: Default::default() };
        let (p, stop) = (f.pids.clone(), f.stop.clone());
        std::thread::spawn(move || unsafe { run(&p, &stop) });
        f
    }

    pub fn set(&self, pids: &[u32]) {
        *self.pids.lock().unwrap_or_else(|e| e.into_inner()) = pids.to_vec();
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Une fenêtre agrandie, et comment elle était avant.
struct Before {
    window: HWND,
    style: isize,
    place: RECT,
    maximized: bool,
}

unsafe fn run(pids: &Mutex<Vec<u32>>, stop: &AtomicBool) {
    let mut m: MSG = zeroed();
    // Crée la file de messages de ce fil : sans elle, F11 n'aurait nulle part où arriver.
    PeekMessageW(&mut m, null_mut(), 0, 0, PM_NOREMOVE);
    let mut held = false;
    let mut big: Option<Before> = None;
    while !stop.load(Ordering::Relaxed) {
        let front = GetForegroundWindow();
        let game = is_game(front, &pids.lock().unwrap_or_else(|e| e.into_inner()));
        let mine = big.as_ref().is_some_and(|b| b.window == front && bare(front));
        // Déjà dans le plein écran du jeu : F11 lui revient, il est seul à pouvoir en sortir.
        // Ailleurs, elle sert aux autres applis.
        let wanted = game && (mine || !(bare(front) && fills(front)));
        if wanted != held {
            if wanted {
                held = RegisterHotKey(null_mut(), KEY, MOD_NOREPEAT, VK_F11 as u32) != 0;
            } else {
                UnregisterHotKey(null_mut(), KEY);
                held = false;
            }
        }
        MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 150, QS_ALLINPUT);
        while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
            if m.message == WM_HOTKEY && m.wParam == KEY as usize && GetForegroundWindow() == front && game {
                match big.take().filter(|_| mine) {
                    Some(b) => shrink(&b),
                    None => big = grow(front),
                }
                log(&format!("  plein écran sans bordure : {}", if big.is_some() { "oui" } else { "non" }));
            }
        }
    }
    if held {
        UnregisterHotKey(null_mut(), KEY);
    }
    if let Some(b) = big.filter(|b| IsWindow(b.window) != 0 && bare(b.window)) {
        shrink(&b);
    }
}

unsafe fn is_game(w: HWND, pids: &[u32]) -> bool {
    let mut pid = 0;
    GetWindowThreadProcessId(w, &mut pid);
    let mut name = [0u16; 32];
    let n = GetClassNameW(w, name.as_mut_ptr(), name.len() as i32).max(0) as usize;
    pids.contains(&pid) && KINDS.contains(&String::from_utf16_lossy(&name[..n]).as_str())
}

/// Sans barre de titre ?
unsafe fn bare(w: HWND) -> bool {
    GetWindowLongPtrW(w, GWL_STYLE) as u32 & WS_CAPTION != WS_CAPTION
}

unsafe fn screen(w: HWND) -> Option<RECT> {
    let mut i: MONITORINFO = zeroed();
    i.cbSize = size_of::<MONITORINFO>() as u32;
    (GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut i) != 0).then_some(i.rcMonitor)
}

unsafe fn fills(w: HWND) -> bool {
    let mut r: RECT = zeroed();
    GetWindowRect(w, &mut r) != 0 && screen(w).is_some_and(|s| r.left <= s.left && r.top <= s.top && r.right >= s.right && r.bottom >= s.bottom)
}

unsafe fn grow(w: HWND) -> Option<Before> {
    let s = screen(w)?;
    let maximized = IsZoomed(w) != 0;
    if maximized {
        ShowWindow(w, SW_RESTORE);
    }
    let mut place: RECT = zeroed();
    GetWindowRect(w, &mut place);
    let style = GetWindowLongPtrW(w, GWL_STYLE);
    SetWindowLongPtrW(w, GWL_STYLE, style & !((WS_CAPTION | WS_THICKFRAME) as isize));
    // Un point de plus en bas : quand la fenêtre fait juste la taille de l'écran, le pilote
    // NVIDIA lui donne l'écran pour elle seule, et l'overlay disparaît de nouveau.
    let ok = SetWindowPos(w, null_mut(), s.left, s.top, s.right - s.left, s.bottom - s.top + 1, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED) != 0;
    let b = Before { window: w, style, place, maximized };
    if !ok {
        shrink(&b);
        return None;
    }
    Some(b)
}

unsafe fn shrink(b: &Before) {
    SetWindowLongPtrW(b.window, GWL_STYLE, b.style);
    let r = &b.place;
    SetWindowPos(b.window, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    if b.maximized {
        ShowWindow(b.window, SW_MAXIMIZE);
    }
}
