//! Icône près de l'horloge : l'appli s'y range quand on ferme sa fenêtre, et le boost
//! reste à portée de clic.

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::win::{self, wide};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Order {
    Open,
    Launch,
    Boost,
    Stop,
    Quit,
}

/// Lignes du menu au moment du clic. Vide : un trait.
type Lines = Box<dyn Fn() -> Vec<(Order, String)> + Send + Sync>;
type Act = Box<dyn Fn(Order) + Send + Sync>;

struct Tray {
    lines: Lines,
    act: Act,
    /// Message de Windows quand sa barre des tâches redémarre : il faut remettre l'icône.
    reborn: u32,
}

static TRAY: OnceLock<Tray> = OnceLock::new();
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Texte au survol, puis message à montrer : titre et contenu.
static TEXTS: Mutex<(String, Option<(String, String)>)> = Mutex::new((String::new(), None));

const CLICK: u32 = WM_APP + 1;
const REFRESH: u32 = WM_APP + 2;

fn copy(to: &mut [u16], s: &str) {
    let n = to.len() - 1;
    // Couper au milieu d'un caractère double donnerait un signe illisible.
    let mut w: Vec<u16> = vec![];
    for c in s.chars() {
        let mut b = [0; 2];
        let e = c.encode_utf16(&mut b);
        if w.len() + e.len() > n {
            break;
        }
        w.extend_from_slice(e);
    }
    to[..w.len()].copy_from_slice(&w);
}

unsafe fn notify(h: HWND, what: NOTIFY_ICON_MESSAGE) -> bool {
    let mut d: NOTIFYICONDATAW = zeroed();
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = h;
    d.uID = 1;
    if what != NIM_DELETE {
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        d.uCallbackMessage = CLICK;
        let (w, hh) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        d.hIcon = LoadImageW(GetModuleHandleW(null()), 1 as *const u16, IMAGE_ICON, w, hh, LR_SHARED) as HICON;
        let mut t = TEXTS.lock().unwrap_or_else(|e| e.into_inner());
        copy(&mut d.szTip, &t.0);
        if let Some((title, text)) = t.1.take() {
            d.uFlags |= NIF_INFO;
            d.dwInfoFlags = NIIF_USER | NIIF_NOSOUND;
            copy(&mut d.szInfoTitle, &title);
            copy(&mut d.szInfo, &text);
        }
    }
    Shell_NotifyIconW(what, &d) != 0
}

unsafe fn refresh(h: HWND, again: bool) {
    if !SHOWN.load(Ordering::Relaxed) {
        notify(h, NIM_DELETE);
    } else if again || !notify(h, NIM_MODIFY) {
        notify(h, NIM_ADD);
    }
}

unsafe fn menu(h: HWND, t: &Tray) {
    let m = CreatePopupMenu();
    if m.is_null() {
        return;
    }
    let lines = (t.lines)();
    for (i, (order, text)) in lines.iter().enumerate() {
        if text.is_empty() {
            AppendMenuW(m, MF_SEPARATOR, 0, null());
        } else {
            AppendMenuW(m, MF_STRING, i + 1, wide(text).as_ptr());
            if *order == Order::Open {
                SetMenuDefaultItem(m, i as u32, 1);
            }
        }
    }
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    // Sans ça, le menu ne se ferme pas quand on clique ailleurs.
    SetForegroundWindow(h);
    let chosen = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, p.x, p.y, 0, h, null());
    PostMessageW(h, WM_NULL, 0, 0);
    DestroyMenu(m);
    if let Some((order, _)) = usize::try_from(chosen - 1).ok().and_then(|i| lines.get(i)) {
        (t.act)(*order);
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(t) = TRAY.get() else { return DefWindowProcW(h, m, w, l) };
    match m {
        CLICK => match l as u32 & 0xFFFF {
            WM_LBUTTONUP => (t.act)(Order::Open),
            WM_RBUTTONUP => menu(h, t),
            _ => {}
        },
        REFRESH => refresh(h, false),
        _ if m == t.reborn && m != 0 => refresh(h, true),
        _ => return DefWindowProcW(h, m, w, l),
    }
    0
}

/// À appeler dans le fil qui reçoit les messages de Windows.
pub fn install(lines: impl Fn() -> Vec<(Order, String)> + Send + Sync + 'static, act: impl Fn(Order) + Send + Sync + 'static) {
    unsafe {
        let reborn = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        if TRAY.set(Tray { lines: Box::new(lines), act: Box::new(act), reborn }).is_err() {
            return;
        }
        dark_menus();
        let class = wide("PleinRegimeIcone");
        let c = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: GetModuleHandleW(null()), lpszClassName: class.as_ptr(), ..zeroed() };
        RegisterClassW(&c);
        let h = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), c.hInstance, null());
        // L'appli a les droits d'administrateur, pas la barre des tâches : sans permission,
        // Windows bloquerait ses messages.
        for m in [reborn, CLICK] {
            ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, null_mut());
        }
        WINDOW.store(h as isize, Ordering::Release);
        if SHOWN.load(Ordering::Relaxed) {
            refresh(h, false);
        }
    }
}

/// Menu sombre, comme l'appli. Windows n'a pas de fonction officielle : ses propres
/// applis passent par celle-ci. Absente, le menu reste clair.
unsafe fn dark_menus() {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    const ALLOW_DARK: i32 = 1;
    if win::windows_build() < 18_362 || !win::load_system("uxtheme.dll") || win::proc_address("ntdll.dll", c"wine_get_version").is_some() {
        return;
    }
    let u = GetModuleHandleW(wide("uxtheme.dll").as_ptr());
    if let (Some(prefer), Some(flush)) = (GetProcAddress(u, 135 as *const u8), GetProcAddress(u, 136 as *const u8)) {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(i32) -> i32>(prefer)(ALLOW_DARK);
        flush();
    }
}

fn ask_refresh() {
    let h = WINDOW.load(Ordering::Acquire);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, REFRESH, 0, 0) };
    }
}

/// Exécute un ordre venu d'ailleurs que de l'icône.
pub fn order(o: Order) {
    if let Some(t) = TRAY.get() {
        (t.act)(o);
    }
}

/// Montre ou retire l'icône.
pub fn show(on: bool) {
    if SHOWN.swap(on, Ordering::Relaxed) != on {
        ask_refresh();
    }
}

/// Texte au survol de l'icône.
pub fn tip(s: &str) {
    let mut t = TEXTS.lock().unwrap_or_else(|e| e.into_inner());
    if t.0 != s {
        t.0 = s.into();
        drop(t);
        ask_refresh();
    }
}

/// Petit message de Windows à côté de l'icône.
pub fn say(title: &str, text: &str) {
    if SHOWN.load(Ordering::Relaxed) {
        TEXTS.lock().unwrap_or_else(|e| e.into_inner()).1 = Some((title.into(), text.into()));
        ask_refresh();
    }
}

/// Avant de quitter : une icône oubliée resterait jusqu'au passage de la souris.
pub fn remove() {
    let h = WINDOW.load(Ordering::Acquire);
    if h != 0 && SHOWN.swap(false, Ordering::Relaxed) {
        unsafe { notify(h as HWND, NIM_DELETE) };
    }
}
