//! Petites enveloppes autour de l'API Windows. Aucune logique métier ici.

use std::collections::HashSet;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Power::*;
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::SystemInformation::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(b: &[u16]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf16_lossy(&b[..n])
}

/// Poignée Windows fermée automatiquement.
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.0) };
        }
    }
}

// ───────────────────────── Processus ─────────────────────────

#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    /// Programme qui l'a lancé.
    pub parent: u32,
    pub name: String,
}

/// Liste des processus. Lecture seule : aucun processus n'est ouvert.
pub fn processes() -> Vec<Proc> {
    let mut out = Vec::with_capacity(256);
    unsafe {
        let h = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        if h.0 == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(h.0, &mut e);
        while ok != 0 {
            out.push(Proc { pid: e.th32ProcessID, parent: e.th32ParentProcessID, name: from_wide(&e.szExeFile) });
            ok = Process32NextW(h.0, &mut e);
        }
    }
    out
}

/// Ces programmes et tout ce qu'ils ont lancé : les pages web d'un jeu sont à lui, même si
/// leur programme porte le nom d'une autre appli. Aucun n'est ouvert pour le savoir.
pub fn family(procs: &[Proc], names: &[String]) -> HashSet<u32> {
    let mut out: HashSet<u32> = procs.iter().filter(|p| names.iter().any(|n| n.eq_ignore_ascii_case(&p.name))).map(|p| p.pid).collect();
    loop {
        let more: Vec<u32> = procs.iter().filter(|p| out.contains(&p.parent) && !out.contains(&p.pid)).map(|p| p.pid).collect();
        if more.is_empty() {
            return out;
        }
        out.extend(more);
    }
}

pub fn family_check() -> bool {
    let p = |pid, parent, name: &str| Proc { pid, parent, name: name.into() };
    let all = [p(4, 0, "System"), p(10, 4, "Steam.exe"), p(20, 10, "Jeu.exe"), p(30, 20, "msedgewebview2.exe"), p(31, 30, "msedgewebview2.exe"), p(40, 4, "msedgewebview2.exe"), p(0, 0, "")];
    let f = family(&all, &["jeu.exe".into()]);
    f == HashSet::from([20, 30, 31]) && family(&all, &["absent.exe".into()]).is_empty()
}

pub fn proc_path(pid: u32) -> Option<String> {
    unsafe {
        let h = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        if h.0.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        (QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut n) != 0)
            .then(|| String::from_utf16_lossy(&buf[..n as usize]))
    }
}

/// Dossier virtuel des applis du Microsoft Store.
pub const STORE: &str = "shell:AppsFolder\\";

/// Identifiant d'une appli du Microsoft Store. Rien pour une appli classique.
pub fn store_app(pid: u32) -> Option<String> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    type Ask = unsafe extern "system" fn(HANDLE, *mut u32, *mut u16) -> u32;
    unsafe {
        let f = GetProcAddress(GetModuleHandleW(wide("kernel32.dll").as_ptr()), c"GetApplicationUserModelId".as_ptr() as _)?;
        let ask: Ask = std::mem::transmute(f);
        let h = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        if h.0.is_null() {
            return None;
        }
        let mut buf = [0u16; 256];
        let mut n = buf.len() as u32;
        let id = (ask(h.0, &mut n, buf.as_mut_ptr()) == 0).then(|| from_wide(&buf))?;
        // « Paquet!Appli », et rien d'autre : ce texte finit dans une commande.
        (id.contains('!') && id.chars().all(|c| c.is_ascii_alphanumeric() || "._-!".contains(c))).then_some(id)
    }
}

/// Une ligne du gestionnaire des tâches.
#[derive(Clone, Debug)]
pub struct Usage {
    pub pid: u32,
    pub name: String,
    /// Temps processeur consommé depuis le lancement, en unités de 100 ns.
    pub cpu: u64,
    /// Mémoire à lui seul.
    pub mem: u64,
    /// Avec ce qu'il partage : fichiers ouverts, échanges avec la carte graphique.
    pub whole: u64,
    /// Mémoire demandée à Windows, même si une partie a été repoussée sur le disque.
    pub wanted: u64,
}

/// Début de SYSTEM_PROCESS_INFORMATION, tel que Windows le renvoie.
#[repr(C)]
struct SysProc {
    next: u32,
    threads: u32,
    private_ws: i64,
    hard_faults: u32,
    threads_max: u32,
    cycles: u64,
    created: i64,
    user: i64,
    kernel: i64,
    name_len: u16,
    name_max: u16,
    name: *const u16,
    base_priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    session: u32,
    key: usize,
    peak_virtual: usize,
    virtual_size: usize,
    faults: u32,
    peak_ws: usize,
    ws: usize,
    quotas: [usize; 4],
    commit: usize,
}

/// Processeur et mémoire de chaque programme, lus d'un bloc auprès de Windows
/// (comme le gestionnaire des tâches) : aucun processus n'est ouvert, les
/// jeux avec anticheat compris.
pub fn usage() -> Vec<Usage> {
    usage_and_threads(&[]).0
}

/// La même chose, avec le temps consommé par chaque fil des programmes nommés :
/// (numéro du fil, temps). Un jeu bloqué par le processeur sature un seul fil.
pub fn usage_and_threads(names: &[String]) -> (Vec<Usage>, Vec<(u32, u64)>) {
    /// Place des fils après la fiche du programme, et taille d'une fiche de fil.
    const THREADS: usize = 0x100;
    const THREAD: usize = 0x50;
    const SYSTEM_PROCESS_INFORMATION: i32 = 5;
    const TOO_SMALL: i32 = 0xC000_0004u32 as i32;
    let mut buf: Vec<u64> = vec![0; 64 * 1024];
    for _ in 0..6 {
        let mut need = 0u32;
        let r = unsafe {
            NtQuerySystemInformation(SYSTEM_PROCESS_INFORMATION, buf.as_mut_ptr() as _, (buf.len() * 8) as u32, &mut need)
        };
        if r == TOO_SMALL {
            let n = (need as usize / 8 + 8192).max(buf.len() * 2);
            buf = vec![0; n];
            continue;
        }
        if r < 0 {
            break;
        }
        let base = buf.as_ptr() as *const u8;
        let end = buf.len() * 8;
        let mut out = Vec::with_capacity(256);
        let mut threads = vec![];
        let mut at = 0usize;
        while at + size_of::<SysProc>() <= end {
            let p = unsafe { std::ptr::read_unaligned(base.add(at) as *const SysProc) };
            let name = if p.name.is_null() || p.name_len == 0 {
                String::new()
            } else {
                String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p.name, p.name_len as usize / 2) })
            };
            if names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                let word = |at: usize| unsafe { std::ptr::read_unaligned(base.add(at) as *const u64) };
                let first = at + THREADS;
                for t in (0..p.threads as usize).map(|i| first + i * THREAD).take_while(|t| t + THREAD <= end) {
                    threads.push((word(t + 0x30) as u32, word(t).saturating_add(word(t + 8))));
                }
            }
            let mem = if p.private_ws > 0 { p.private_ws as u64 } else { p.ws as u64 };
            out.push(Usage { pid: p.pid as u32, name, cpu: (p.user + p.kernel).max(0) as u64, mem, whole: (p.ws as u64).max(mem), wanted: p.commit as u64 });
            if p.next == 0 {
                break;
            }
            at += p.next as usize;
        }
        return (out, threads);
    }
    (vec![], vec![])
}

/// Change la priorité et renvoie l'ancienne.
pub fn set_priority(pid: u32, class: u32) -> Option<u32> {
    unsafe {
        let h = Handle(OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        if h.0.is_null() {
            return None;
        }
        let old = GetPriorityClass(h.0);
        (old != 0 && SetPriorityClass(h.0, class) != 0).then_some(old)
    }
}

/// Mode économe (EcoQoS) : Windows garde les cœurs rapides pour le reste.
pub fn set_eco(pid: u32, on: bool) {
    unsafe {
        let h = Handle(OpenProcess(PROCESS_SET_INFORMATION, 0, pid));
        if h.0.is_null() {
            return;
        }
        let s = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
            StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
        };
        SetProcessInformation(
            h.0,
            ProcessPowerThrottling,
            &s as *const _ as *const c_void,
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
    }
}

/// Importance d'un programme pour la mémoire, de 1 à 5. Quand la place manque,
/// Windows reprend d'abord celle des moins importants. Renvoie l'ancienne valeur.
pub fn set_memory_priority(pid: u32, level: u32) -> Option<u32> {
    unsafe {
        let h = Handle(OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        if h.0.is_null() {
            return None;
        }
        const SIZE: u32 = size_of::<MEMORY_PRIORITY_INFORMATION>() as u32;
        let mut old = MEMORY_PRIORITY_INFORMATION { MemoryPriority: 0 };
        if GetProcessInformation(h.0, ProcessMemoryPriority, &mut old as *mut _ as *mut c_void, SIZE) == 0 {
            return None;
        }
        let new = MEMORY_PRIORITY_INFORMATION { MemoryPriority: level };
        let ok = SetProcessInformation(h.0, ProcessMemoryPriority, &new as *const _ as *const c_void, SIZE) != 0;
        ok.then_some(old.MemoryPriority)
    }
}

pub fn trim_memory(pid: u32) {
    unsafe {
        let h = Handle(OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
        if !h.0.is_null() {
            K32EmptyWorkingSet(h.0);
        }
    }
}

struct WindowSearch<'a> {
    pids: &'a [u32],
    found: Vec<HWND>,
}

unsafe extern "system" fn collect_windows(hwnd: HWND, l: LPARAM) -> BOOL {
    let s = &mut *(l as *mut WindowSearch);
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if s.pids.contains(&pid) && IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 {
        s.found.push(hwnd);
    }
    1
}

fn visible_windows(pids: &[u32]) -> Vec<HWND> {
    let mut s = WindowSearch { pids, found: vec![] };
    unsafe { EnumWindows(Some(collect_windows), &mut s as *mut _ as LPARAM) };
    s.found
}

pub fn pids_named(names: &[String]) -> Vec<u32> {
    processes()
        .into_iter()
        .filter(|p| names.iter().any(|n| p.name.eq_ignore_ascii_case(n)))
        .map(|p| p.pid)
        .collect()
}

pub fn running(names: &[String]) -> bool {
    !pids_named(names).is_empty()
}

pub fn has_window(names: &[String]) -> bool {
    any_window(&pids_named(names))
}

/// Un de ces programmes a-t-il une fenêtre, même réduite ? Aucun processus n'est ouvert.
pub fn any_window(pids: &[u32]) -> bool {
    !pids.is_empty() && !visible_windows(pids).is_empty()
}

/// Attend que ces programmes se terminent d'eux-mêmes.
pub fn wait_gone(names: &[String], max: Duration) -> bool {
    let end = Instant::now() + max;
    while Instant::now() < end {
        if pids_named(names).is_empty() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

/// Programmes ouverts avec une vraie fenêtre : (exe, titre de la fenêtre).
pub fn windowed_programs() -> Vec<(String, String)> {
    // Sans la nôtre, quel que soit le nom donné à son fichier.
    let me = unsafe { GetCurrentProcessId() };
    let procs: Vec<Proc> = processes().into_iter().filter(|p| p.pid != me).collect();
    let all: Vec<u32> = procs.iter().map(|p| p.pid).collect();
    let mut out: Vec<(String, String)> = vec![];
    for w in visible_windows(&all) {
        let mut pid = 0;
        let mut t = [0u16; 200];
        unsafe {
            GetWindowThreadProcessId(w, &mut pid);
            GetWindowTextW(w, t.as_mut_ptr(), t.len() as i32);
        }
        if let Some(p) = procs.iter().find(|p| p.pid == pid) {
            if !out.iter().any(|(n, _)| n.eq_ignore_ascii_case(&p.name)) {
                out.push((p.name.clone(), from_wide(&t)));
            }
        }
    }
    out
}

/// Dit à un navigateur que Windows se ferme. Il enregistre alors tous ses onglets et
/// s'arrête sans poser de question, comme à l'extinction du PC. Vrai s'il est parti.
pub fn end_session(names: &[String]) -> bool {
    const PATIENCE: u32 = 4000;
    let ask = |w: HWND, m: u32| unsafe {
        let mut r = 0usize;
        SendMessageTimeoutW(w, m, (m == WM_ENDSESSION) as usize, 0, SMTO_ABORTIFHUNG, PATIENCE, &mut r) != 0 && r != 0
    };
    for w in visible_windows(&pids_named(names)) {
        // Firefox attend la question avant l'ordre ; les autres n'en tiennent pas compte.
        ask(w, WM_QUERYENDSESSION);
        ask(w, WM_ENDSESSION);
    }
    wait_gone(names, Duration::from_secs(6))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Closed {
    Yes,
    /// Une fenêtre est restée ouverte (téléchargement, question…) : on n'insiste pas.
    Refused,
    /// Plus de fenêtre, mais l'appli se relance toute seule.
    Back,
}

/// Demande poliment aux applis de se fermer, puis termine seulement celles
/// qui n'ont plus aucune fenêtre (réduites dans la barre des tâches).
pub fn close_app(names: &[String]) -> Closed {
    let pids = pids_named(names);
    for w in visible_windows(&pids) {
        unsafe { PostMessageW(w, WM_CLOSE, 0, 0) };
    }
    let end = Instant::now() + Duration::from_secs(5);
    let mut left = pids_named(names);
    while Instant::now() < end && !left.is_empty() && !visible_windows(&left).is_empty() {
        std::thread::sleep(Duration::from_millis(200));
        left = pids_named(names);
    }
    if !visible_windows(&left).is_empty() {
        return Closed::Refused;
    }
    // Laisse le temps d'enregistrer avant de terminer ce qui reste en arrière-plan.
    if !left.is_empty() {
        std::thread::sleep(Duration::from_millis(900));
    }
    // Une partie de l'appli peut relancer l'autre le temps qu'on les termine : on repasse.
    for _ in 0..4 {
        let left = pids_named(names);
        if left.is_empty() {
            // Le temps de voir si elle revient.
            std::thread::sleep(Duration::from_millis(250));
            if pids_named(names).is_empty() {
                return Closed::Yes;
            }
            continue;
        }
        for pid in left {
            unsafe {
                let h = Handle(OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid));
                if !h.0.is_null() && TerminateProcess(h.0, 0) != 0 {
                    WaitForSingleObject(h.0, 1500);
                }
            }
        }
    }
    if pids_named(names).is_empty() { Closed::Yes } else { Closed::Back }
}

// ───────────────────────── Mémoire et processeur ─────────────────────────

#[derive(Clone, Copy, Default, Debug)]
pub struct Mem {
    pub total: u64,
    pub free: u64,
    /// Mémoire promise aux programmes. Bien au-delà de `total`, Windows doit sans
    /// cesse déplacer des morceaux vers le disque.
    pub promised: u64,
}
impl Mem {
    pub fn used_ratio(&self) -> f32 {
        if self.total == 0 { 0.0 } else { 1.0 - self.free as f32 / self.total as f32 }
    }
}

/// Temps processeur consommé par l'appli elle-même depuis son ouverture.
pub fn own_cpu() -> Duration {
    unsafe {
        let mut t: [FILETIME; 4] = zeroed();
        let [a, b, kernel, user] = &mut t;
        GetProcessTimes(GetCurrentProcess(), a, b, kernel, user);
        let v = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
        Duration::from_nanos((v(kernel) + v(user)) * 100)
    }
}

pub fn memory() -> Mem {
    unsafe {
        let mut m: MEMORYSTATUSEX = zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        GlobalMemoryStatusEx(&mut m);
        Mem { total: m.ullTotalPhys, free: m.ullAvailPhys, promised: m.ullTotalPageFile.saturating_sub(m.ullAvailPageFile) }
    }
}

/// Taille maximale du fichier d'échange en Mo, s'il est réglé à la main. Zéro : coupé.
pub fn fixed_page_file() -> Option<u64> {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    let k = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Memory Management").ok()?;
    page_file_size(&k.get_value::<Vec<String>, _>("PagingFiles").ok()?)
}

/// « ?:\\pagefile.sys » ou « C:\\pagefile.sys 0 0 » : Windows choisit la taille.
fn page_file_size(lines: &[String]) -> Option<u64> {
    let mut sum = 0;
    for l in lines.iter().filter(|l| !l.trim().is_empty()) {
        let end: Vec<u64> = l.split_whitespace().rev().take(2).filter_map(|x| x.parse().ok()).collect();
        match end[..] {
            [max, min] if max > 0 || min > 0 => sum += max.max(min),
            _ => return None,
        }
    }
    Some(sum)
}

pub fn page_file_check() -> bool {
    let f = |l: &[&str]| page_file_size(&l.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    f(&["?:\\pagefile.sys"]).is_none()
        && f(&["C:\\pagefile.sys 0 0"]).is_none()
        && f(&["C:\\pagefile.sys 800 1600"]) == Some(1600)
        && f(&[""]) == Some(0)
}

/// Pages relues sur le disque depuis le démarrage, faute de place en mémoire.
pub fn pages_read() -> Option<u32> {
    const SYSTEM_PERFORMANCE_INFORMATION: i32 = 2;
    /// Rang du champ PageReadCount, en mots de 4 octets.
    const PAGE_READ_COUNT: usize = 20;
    let mut b = [0u32; 512];
    let mut need = 0u32;
    let r = unsafe { NtQuerySystemInformation(SYSTEM_PERFORMANCE_INFORMATION, b.as_mut_ptr() as _, 2048, &mut need) };
    (r >= 0).then_some(b[PAGE_READ_COUNT])
}

#[derive(Default)]
pub struct CpuMeter {
    idle: u64,
    total: u64,
}
impl CpuMeter {
    pub fn sample(&mut self) -> f32 {
        let q = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        unsafe {
            let (mut i, mut k, mut u): (FILETIME, FILETIME, FILETIME) = (zeroed(), zeroed(), zeroed());
            if GetSystemTimes(&mut i, &mut k, &mut u) == 0 {
                return 0.0;
            }
            let (idle, total) = (q(i), q(k) + q(u));
            let (di, dt) = (idle.saturating_sub(self.idle), total.saturating_sub(self.total));
            self.idle = idle;
            self.total = total;
            if dt == 0 { 0.0 } else { (1.0 - di as f32 / dt as f32).clamp(0.0, 1.0) }
        }
    }
}

fn enable_privilege(name: &str) -> bool {
    unsafe {
        let mut t: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t) == 0 {
            return false;
        }
        let t = Handle(t);
        let mut p: TOKEN_PRIVILEGES = zeroed();
        p.PrivilegeCount = 1;
        p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        if LookupPrivilegeValueW(null(), wide(name).as_ptr(), &mut p.Privileges[0].Luid) == 0 {
            return false;
        }
        AdjustTokenPrivileges(t.0, 0, &p, 0, null_mut(), null_mut()) != 0 && GetLastError() == 0
    }
}

#[link(name = "ntdll")]
extern "system" {
    fn NtSetSystemInformation(class: i32, info: *mut c_void, len: u32) -> i32;
    fn NtQuerySystemInformation(class: i32, info: *mut c_void, len: u32, need: *mut u32) -> i32;
}

fn memory_command(mut cmd: i32) -> bool {
    const SYSTEM_MEMORY_LIST_INFORMATION: i32 = 80;
    enable_privilege("SeProfileSingleProcessPrivilege")
        && unsafe { NtSetSystemInformation(SYSTEM_MEMORY_LIST_INFORMATION, &mut cmd as *mut _ as *mut c_void, 4) >= 0 }
}

/// Libère la mémoire que Windows garde en réserve (« en veille »).
pub fn purge_standby() -> bool {
    memory_command(4)
}

// ───────────────────────── Alimentation ─────────────────────────

pub fn guid_to_string(g: &GUID) -> String {
    let d = g.data4;
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}

pub fn guid_from_str(s: &str) -> Option<GUID> {
    let h: String = s.trim().chars().filter(|c| *c != '-').collect();
    (h.len() == 32).then(|| u128::from_str_radix(&h, 16).ok().map(GUID::from_u128)).flatten()
}

pub fn active_power_plan() -> Option<String> {
    unsafe {
        let mut p: *mut GUID = null_mut();
        if PowerGetActiveScheme(null_mut(), &mut p) != 0 || p.is_null() {
            return None;
        }
        let s = guid_to_string(&*p);
        LocalFree(p as _);
        Some(s)
    }
}

pub fn set_power_plan(guid: &str) -> bool {
    guid_from_str(guid).is_some_and(|g| unsafe { PowerSetActiveScheme(null_mut(), &g) == 0 })
}

/// Copie un mode d'alimentation, même s'il est caché, et renvoie son identifiant.
pub fn duplicate_power_plan(guid: &str) -> Option<String> {
    let g = guid_from_str(guid)?;
    unsafe {
        let mut p: *mut GUID = null_mut();
        if PowerDuplicateScheme(null_mut(), &g, &mut p) != 0 || p.is_null() {
            return None;
        }
        let s = guid_to_string(&*p);
        LocalFree(p as _);
        Some(s)
    }
}

pub fn delete_power_plan(guid: &str) -> bool {
    guid_from_str(guid).is_some_and(|g| unsafe { PowerDeleteScheme(null_mut(), &g) == 0 })
}

pub fn on_battery() -> bool {
    unsafe {
        let mut s: SYSTEM_POWER_STATUS = zeroed();
        GetSystemPowerStatus(&mut s) != 0 && s.ACLineStatus == 0
    }
}

/// Une batterie est présente : c'est un portable.
pub fn is_laptop() -> bool {
    unsafe {
        let mut s: SYSTEM_POWER_STATUS = zeroed();
        // 128 : aucune batterie. 255 : Windows ne sait pas.
        GetSystemPowerStatus(&mut s) != 0 && s.BatteryFlag != 255 && s.BatteryFlag & 128 == 0
    }
}

/// Dossier système donné par Windows, et non par une variable modifiable.
fn windows_folder(system: bool) -> PathBuf {
    let mut b = [0u16; 260];
    let n = unsafe { if system { GetSystemDirectoryW(b.as_mut_ptr(), 260) } else { GetWindowsDirectoryW(b.as_mut_ptr(), 260) } };
    PathBuf::from(if n == 0 || n > 259 { "C:\\Windows".to_string() } else { from_wide(&b) })
}

/// Lance un outil de Windows sans fenêtre et renvoie sa sortie. Chemin complet :
/// un faux outil posé à côté de l'appli ne doit pas pouvoir prendre sa place.
pub fn run_hidden(exe: &str, args: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let o = std::process::Command::new(windows_folder(true).join(exe)).args(args).creation_flags(CREATE_NO_WINDOW).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

// ───────────────────────── Services ─────────────────────────

struct Svc(SC_HANDLE);
impl Drop for Svc {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseServiceHandle(self.0) };
        }
    }
}

fn open_service(name: &str, access: u32) -> Option<(Svc, Svc)> {
    unsafe {
        let m = Svc(OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT));
        if m.0.is_null() {
            return None;
        }
        let s = Svc(OpenServiceW(m.0, wide(name).as_ptr(), access));
        (!s.0.is_null()).then_some((m, s))
    }
}

/// Zéro si le service n'existe pas.
fn service_state(name: &str) -> u32 {
    open_service(name, SERVICE_QUERY_STATUS).map_or(0, |(_m, s)| unsafe {
        let mut st: SERVICE_STATUS = zeroed();
        if QueryServiceStatus(s.0, &mut st) != 0 { st.dwCurrentState } else { 0 }
    })
}

pub fn service_running(name: &str) -> bool {
    service_state(name) == SERVICE_RUNNING
}

pub fn stop_service(name: &str) -> bool {
    open_service(name, SERVICE_STOP).is_some_and(|(_m, s)| unsafe {
        let mut st: SERVICE_STATUS = zeroed();
        ControlService(s.0, SERVICE_CONTROL_STOP, &mut st) != 0
    })
}

/// Faux aussi pour un service en train de s'arrêter : il faudra réessayer.
pub fn start_service(name: &str) -> bool {
    open_service(name, SERVICE_START).is_some_and(|(_m, s)| unsafe { StartServiceW(s.0, 0, null()) != 0 })
        || matches!(service_state(name), SERVICE_RUNNING | SERVICE_START_PENDING)
}

/// Services que font tourner ces programmes.
pub fn services_of(pids: &[u32]) -> Vec<String> {
    unsafe {
        let m = Svc(OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE));
        if m.0.is_null() || pids.is_empty() {
            return vec![];
        }
        let (mut need, mut n, mut from) = (0u32, 0u32, 0u32);
        let mut ask = |buf: *mut u8, size: u32| {
            from = 0;
            EnumServicesStatusExW(m.0, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, buf, size, &mut need, &mut n, &mut from, null());
            (need, n)
        };
        let size = ask(null_mut(), 0).0 + 4096;
        let mut buf = vec![0u64; size as usize / 8 + 1];
        let n = ask(buf.as_mut_ptr() as *mut u8, size).1;
        let list = std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, n as usize);
        let name = |p: *const u16| from_wide(std::slice::from_raw_parts(p, (0..256).take_while(|i| *p.add(*i) != 0).count()));
        list.iter().filter(|s| pids.contains(&s.ServiceStatusProcess.dwProcessId)).map(|s| name(s.lpServiceName)).collect()
    }
}

/// Mode de démarrage d'un service : 2 automatique, 3 à la demande, 4 désactivé.
pub fn service_start_type(name: &str) -> Option<u32> {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(format!("SYSTEM\\CurrentControlSet\\Services\\{name}")).ok()?.get_value("Start").ok()
}

pub fn set_service_start_type(name: &str, start: u32) -> bool {
    open_service(name, SERVICE_CHANGE_CONFIG).is_some_and(|(_m, s)| unsafe {
        ChangeServiceConfigW(
            s.0, SERVICE_NO_CHANGE, start, SERVICE_NO_CHANGE, null(), null(), null_mut(), null(), null(), null(), null(),
        ) != 0
    })
}

/// Relance un service, en patientant le temps qu'il finisse de s'arrêter.
pub fn start_service_patiently(name: &str) -> bool {
    (0..14).any(|i| {
        std::thread::sleep(Duration::from_millis(if i == 0 { 0 } else { 600 }));
        start_service(name)
    })
}

/// Les notifications ne relisent leur réglage qu'au redémarrage de leur service.
/// Windows en crée un par session ouverte, avec un suffixe : on les cherche.
pub fn restart_notifications() -> bool {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SYSTEM\\CurrentControlSet\\Services") else { return false };
    let mine: Vec<String> = k.enum_keys().flatten().filter(|n| n.starts_with("WpnUserService_") && service_running(n)).collect();
    !mine.is_empty() && mine.iter().fold(true, |ok, n| stop_service(n) && start_service_patiently(n) && ok)
}

// ───────────────────────── Écran ─────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Mode {
    pub w: u32,
    pub h: u32,
    pub hz: u32,
}

fn devmode() -> DEVMODEW {
    let mut d: DEVMODEW = unsafe { zeroed() };
    d.dmSize = size_of::<DEVMODEW>() as u16;
    d
}

pub fn current_mode() -> Option<Mode> {
    let mut d = devmode();
    unsafe {
        (EnumDisplaySettingsW(null(), ENUM_CURRENT_SETTINGS, &mut d) != 0)
            .then_some(Mode { w: d.dmPelsWidth, h: d.dmPelsHeight, hz: d.dmDisplayFrequency })
    }
}

pub fn all_modes() -> Vec<Mode> {
    let mut v = vec![];
    let mut i = 0;
    let mut d = devmode();
    while unsafe { EnumDisplaySettingsW(null(), i, &mut d) } != 0 {
        let m = Mode { w: d.dmPelsWidth, h: d.dmPelsHeight, hz: d.dmDisplayFrequency };
        if d.dmBitsPerPel == 32 && !v.contains(&m) {
            v.push(m);
        }
        i += 1;
    }
    v
}

fn change_mode(m: Mode, flags: CDS_TYPE) -> bool {
    let mut d = devmode();
    d.dmPelsWidth = m.w;
    d.dmPelsHeight = m.h;
    d.dmDisplayFrequency = m.hz;
    d.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
    unsafe {
        ChangeDisplaySettingsExW(null(), &d, null_mut(), CDS_TEST, null()) == DISP_CHANGE_SUCCESSFUL
            && ChangeDisplaySettingsExW(null(), &d, null_mut(), flags, null()) == DISP_CHANGE_SUCCESSFUL
    }
}

/// Changement temporaire : Windows l'annule de lui-même si l'appli s'arrête.
pub fn set_mode_temporary(m: Mode) -> bool {
    change_mode(m, CDS_FULLSCREEN)
}

pub fn set_mode_permanent(m: Mode) -> bool {
    change_mode(m, CDS_UPDATEREGISTRY)
}

pub fn reset_mode() {
    unsafe { ChangeDisplaySettingsExW(null(), null(), null_mut(), 0, null()) };
}

/// Place disponible sans la barre des tâches, sur l'écran où se trouve ce point :
/// gauche, haut, droite, bas, en pixels.
pub fn work_area(x: i32, y: i32) -> Option<[i32; 4]> {
    unsafe {
        let mut i: MONITORINFO = zeroed();
        i.cbSize = size_of::<MONITORINFO>() as u32;
        let r = GetMonitorInfoW(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST), &mut i) != 0;
        let a = i.rcWork;
        (r && a.right > a.left && a.bottom > a.top).then_some([a.left, a.top, a.right, a.bottom])
    }
}

/// Échelle d'affichage de l'écran principal : 1,25 pour « 125 % ».
pub fn screen_scale() -> f32 {
    unsafe {
        let dc = GetDC(null_mut());
        let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
        ReleaseDC(null_mut(), dc);
        if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 }
    }
}

pub fn screen_count() -> i32 {
    unsafe { GetSystemMetrics(SM_CMONITORS) }
}

/// N'allume que l'écran principal. Rien n'est enregistré dans Windows :
/// `restore_screens` (ou un redémarrage) ramène la disposition habituelle.
pub fn main_screen_only() -> bool {
    use windows_sys::Win32::Devices::Display::*;
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != 0 {
            return false;
        }
        let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = vec![zeroed(); np as usize];
        let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = vec![zeroed(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), null_mut()) != 0 {
            return false;
        }
        paths.truncate(np as usize);
        modes.truncate(nm as usize);
        if paths.len() < 2 {
            return false;
        }
        // L'écran principal est celui placé en (0, 0).
        let main = paths.iter().find(|p| {
            modes.get(p.sourceInfo.Anonymous.modeInfoIdx as usize).is_some_and(|m| {
                m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE && {
                    let o = m.Anonymous.sourceMode.position;
                    o.x == 0 && o.y == 0
                }
            })
        });
        let Some(mut p) = main.copied() else { return false };
        // On ne transmet que l'image et le signal de cet écran, renumérotés.
        let (i, j) = (p.sourceInfo.Anonymous.modeInfoIdx as usize, p.targetInfo.Anonymous.modeInfoIdx as usize);
        let (Some(src), Some(dst)) = (modes.get(i).copied(), modes.get(j).copied()) else { return false };
        p.sourceInfo.Anonymous.modeInfoIdx = 0;
        p.targetInfo.Anonymous.modeInfoIdx = 1;
        let keep = [src, dst];
        SetDisplayConfig(1, &p, 2, keep.as_ptr(), SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES) == 0
    }
}

pub fn restore_screens() -> bool {
    use windows_sys::Win32::Devices::Display::*;
    unsafe { SetDisplayConfig(0, null(), 0, null(), SDC_APPLY | SDC_USE_DATABASE_CURRENT) == 0 }
}

// ───────────────────────── Effets visuels ─────────────────────────

pub fn animations_enabled() -> bool {
    let mut v: BOOL = 1;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut v as *mut _ as *mut c_void, 0) };
    v != 0
}

/// `lasting` : le choix tient aussi après un redémarrage.
pub fn set_animations(on: bool, lasting: bool) {
    let how = if lasting { SPIF_SENDCHANGE | SPIF_UPDATEINIFILE } else { SPIF_SENDCHANGE };
    unsafe { SystemParametersInfoW(SPI_SETCLIENTAREAANIMATION, 0, on as usize as *mut c_void, how) };
}

pub fn broadcast_theme_change() {
    let p = wide("ImmersiveColorSet");
    let mut r = 0usize;
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, p.as_ptr() as LPARAM, SMTO_ABORTIFHUNG, 300, &mut r)
    };
}

// ───────────────────────── Divers ─────────────────────────

static AT_SHUTDOWN: OnceLock<fn()> = OnceLock::new();

unsafe extern "system" fn shutdown_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            // Faux si l'extinction a été annulée entre-temps.
            if let (true, Some(f)) = (w != 0, AT_SHUTDOWN.get()) {
                f();
            }
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

/// À lancer dans son propre fil. Appelle `on_key` à chaque Ctrl + Alt + `key`, même
/// en jeu, et `at_shutdown` quand Windows s'éteint ou ferme la session.
/// `taken` est appelé si une autre appli utilise déjà ce raccourci.
pub fn listen(key: char, on_key: impl Fn(), taken: impl Fn(), at_shutdown: fn()) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    let _ = AT_SHUTDOWN.set(at_shutdown);
    unsafe {
        // Fenêtre jamais montrée : seule une fenêtre est prévenue de l'extinction.
        let class = wide("PleinRegimeVeille");
        let c = WNDCLASSW { lpfnWndProc: Some(shutdown_proc), hInstance: GetModuleHandleW(null()), lpszClassName: class.as_ptr(), ..zeroed() };
        RegisterClassW(&c);
        CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), c.hInstance, null());
        let mut m: MSG = zeroed();
        // Crée la file de messages de ce fil avant d'y inscrire le raccourci.
        PeekMessageW(&mut m, null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
        if RegisterHotKey(null_mut(), 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key as u32) == 0 {
            taken();
        }
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if m.message == WM_HOTKEY {
                on_key();
            } else {
                DispatchMessageW(&m);
            }
        }
    }
}

/// Charge une bibliothèque du dossier système, et de nulle part ailleurs.
pub fn load_system(dll: &str) -> bool {
    use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    unsafe { !LoadLibraryExW(wide(dll).as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32).is_null() }
}

/// Poignée WinHTTP fermée automatiquement.
struct Web(*mut c_void);
impl Drop for Web {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { windows_sys::Win32::Networking::WinHttp::WinHttpCloseHandle(self.0) };
        }
    }
}

/// Lit une page en HTTPS, avec les réglages réseau de Windows. Rien si le site
/// répond autre chose que 200, ou plus que `max` octets.
pub fn download(url: &str, max: usize) -> Option<Vec<u8>> {
    use windows_sys::Win32::Networking::WinHttp::*;
    let test = cfg!(feature = "demo") && url.starts_with("http://127.0.0.1");
    let rest = url.strip_prefix(if test { "http://" } else { "https://" })?;
    let (host, path) = rest.split_once('/')?;
    let (host, port) = match host.split_once(':') {
        Some((h, p)) if test => (h, p.parse().ok()?),
        Some(_) => return None,
        None => (host, INTERNET_DEFAULT_HTTPS_PORT),
    };
    unsafe {
        let open = |p: *mut c_void| (!p.is_null()).then_some(Web(p));
        let agent = wide(concat!("PleinRegime/", env!("CARGO_PKG_VERSION")));
        let s = open(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        WinHttpSetTimeouts(s.0, 6000, 6000, 8000, 15000);
        let c = open(WinHttpConnect(s.0, wide(host).as_ptr(), port, 0))?;
        let secure = if test { 0 } else { WINHTTP_FLAG_SECURE };
        let r = open(WinHttpOpenRequest(c.0, wide("GET").as_ptr(), wide(&format!("/{path}")).as_ptr(), null(), null(), null(), secure))?;
        if WinHttpSendRequest(r.0, null(), 0, null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(r.0, null_mut()) == 0 {
            return None;
        }
        let (mut code, mut len) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        if WinHttpQueryHeaders(r.0, what, null(), &mut code as *mut _ as *mut c_void, &mut len, null_mut()) == 0 || code != 200 {
            return None;
        }
        let mut out = vec![];
        let mut part = vec![0u8; 64 << 10];
        loop {
            let mut n = 0u32;
            if WinHttpReadData(r.0, part.as_mut_ptr() as *mut c_void, part.len() as u32, &mut n) == 0 {
                return None;
            }
            if n == 0 {
                return Some(out);
            }
            out.extend_from_slice(&part[..n as usize]);
            if out.len() > max {
                return None;
            }
        }
    }
}

/// Adresse d'une fonction d'une bibliothèque Windows déjà chargée.
pub fn proc_address(dll: &str, name: &std::ffi::CStr) -> Option<usize> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    unsafe {
        let m = GetModuleHandleW(wide(dll).as_ptr());
        if m.is_null() {
            return None;
        }
        GetProcAddress(m, name.as_ptr() as *const u8).map(|f| f as usize)
    }
}

const TASK: &str = "Plein Regime";

/// Copie de l'appli dans Program Files. Une tâche lancée avec les droits
/// d'administrateur ne doit pas viser un dossier où n'importe quel programme
/// peut écrire, comme Téléchargements. Renvoie aussi si c'est elle qui tourne.
fn protected_copy() -> Option<(PathBuf, bool)> {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    let k = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\Microsoft\\Windows\\CurrentVersion").ok()?;
    let dest = PathBuf::from(k.get_value::<String, _>("ProgramFilesDir").ok()?).join("Plein Regime").join("PleinRegime.exe");
    let me = std::env::current_exe().ok()?;
    let same = me.to_string_lossy().eq_ignore_ascii_case(&dest.to_string_lossy());
    Some((dest, same))
}

/// Tâche Windows qui ouvre l'appli réduite à l'ouverture de session.
pub fn set_autostart(on: bool) -> bool {
    let Some((exe, same)) = protected_copy() else { return false };
    let Some(dir) = exe.parent() else { return false };
    if !on {
        let ok = run_hidden("schtasks.exe", &["/Delete", "/TN", TASK, "/F"]).is_some();
        if !same {
            let _ = std::fs::remove_file(&exe);
            let _ = std::fs::remove_dir(dir);
        }
        return ok;
    }
    if !same {
        let _ = std::fs::create_dir_all(dir);
        let copied = std::env::current_exe().and_then(|me| std::fs::copy(me, &exe)).is_ok();
        // Copie déjà en service ailleurs : celle qui existe convient.
        if !copied && !exe.is_file() {
            return false;
        }
    }
    // Sans ces réglages, Windows arrêterait l'appli au bout de trois jours et la
    // lancerait en priorité basse, dont les jeux ouverts par elle hériteraient.
    let esc = |s: String| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let user = esc(format!("{}\\{}", var("USERDOMAIN"), var("USERNAME")));
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{}</Command><Arguments>--reduit</Arguments></Exec></Actions>
</Task>
"#,
        esc(exe.to_string_lossy().into_owned())
    );
    let file = dir.join("tache.xml");
    let bytes: Vec<u8> = [0xFF, 0xFE].into_iter().chain(xml.encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let ok = std::fs::write(&file, bytes).is_ok()
        && run_hidden("schtasks.exe", &["/Create", "/TN", TASK, "/XML", &file.to_string_lossy(), "/F"]).is_some();
    let _ = std::fs::remove_file(&file);
    ok
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Date {
    pub y: u16,
    pub mo: u16,
    pub d: u16,
    pub h: u16,
    pub mi: u16,
}

pub fn now() -> Date {
    unsafe {
        let mut t: SYSTEMTIME = zeroed();
        GetLocalTime(&mut t);
        Date { y: t.wYear, mo: t.wMonth, d: t.wDay, h: t.wHour, mi: t.wMinute }
    }
}

/// Une fonction d'une bibliothèque de Windows, si ce Windows l'a.
pub fn system(dll: &str, name: &std::ffi::CStr) -> Option<unsafe extern "system" fn() -> isize> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    unsafe {
        let m = LoadLibraryExW(wide(dll).as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if m.is_null() { None } else { GetProcAddress(m, name.as_ptr() as *const u8) }
    }
}

/// Empêche le PC de s'endormir, le temps d'une installation.
pub fn stay_awake(on: bool) {
    unsafe { SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS }) };
}

/// Noms des cartes graphiques branchées.
pub fn adapters() -> Vec<String> {
    let mut out = vec![];
    let mut d: DISPLAY_DEVICEW = unsafe { zeroed() };
    d.cb = size_of::<DISPLAY_DEVICEW>() as u32;
    let mut i = 0;
    while unsafe { EnumDisplayDevicesW(null(), i, &mut d, 0) } != 0 {
        let n = d.DeviceString.iter().position(|c| *c == 0).unwrap_or(d.DeviceString.len());
        out.push(String::from_utf16_lossy(&d.DeviceString[..n]));
        i += 1;
    }
    out
}

pub fn disk_free(path: &str) -> Option<(u64, u64)> {
    let (mut free, mut total) = (0u64, 0u64);
    unsafe {
        (GetDiskFreeSpaceExW(wide(path).as_ptr(), &mut free, &mut total, null_mut()) != 0).then_some((free, total))
    }
}

pub fn uptime() -> Duration {
    Duration::from_millis(unsafe { GetTickCount64() })
}

/// Attend la fin de la copie dont celle-ci prend la suite, puis laisse à la carte graphique
/// le temps de revenir.
pub fn wait_for_end() {
    const SYNCHRONIZE: u32 = 0x0010_0000;
    for _ in 0..100 {
        let h = unsafe { OpenMutexW(SYNCHRONIZE, 0, wide(INSTANCE).as_ptr()) };
        if h.is_null() {
            break;
        }
        unsafe { CloseHandle(h) };
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(2));
}

const INSTANCE: &str = "PleinRegime_instance_unique";

/// Faux si l'appli est déjà ouverte : sa fenêtre revient alors devant. Une version
/// plus ancienne, elle, remet tout en état, se ferme et laisse la place.
pub fn single_instance(title: &str) -> bool {
    unsafe {
        let h = CreateMutexW(null(), 0, wide(INSTANCE).as_ptr());
        if h.is_null() || GetLastError() != ERROR_ALREADY_EXISTS {
            return true; // la poignée reste ouverte volontairement jusqu'à la fin
        }
        let w = FindWindowW(null(), wide(title).as_ptr());
        if w.is_null() {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        let mine = std::env::current_exe().ok().and_then(|p| file_version(&p.to_string_lossy()));
        let theirs = proc_path(pid).and_then(|p| file_version(&p));
        if matches!((theirs, mine), (Some(t), Some(m)) if t < m) {
            let p = Handle(OpenProcess(PROCESS_SYNCHRONIZE, 0, pid));
            PostMessageW(w, WM_CLOSE, FOR_GOOD, 0);
            if !p.0.is_null() && WaitForSingleObject(p.0, 45_000) == WAIT_OBJECT_0 {
                return true;
            }
        }
        bring(w);
        false
    }
}

pub fn error_box(title: &str, text: &str) {
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide(title).as_ptr(), MB_OK | MB_ICONERROR) };
}

/// Fin immédiate, une fois tout enregistré et rétabli.
pub fn quit() -> ! {
    crate::tray::remove();
    unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    std::process::exit(0)
}

// ───────────────────────── Lancement ─────────────────────────

/// Jeton de l'utilisateur normal, pris sur le bureau Windows : les jeux et
/// navigateurs ne doivent pas hériter de nos droits d'administrateur.
unsafe fn desktop_token() -> Option<Handle> {
    let w = GetShellWindow();
    let mut pid = 0;
    if w.is_null() || GetWindowThreadProcessId(w, &mut pid) == 0 {
        return None;
    }
    let p = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid));
    let mut t: HANDLE = null_mut();
    if p.0.is_null() || OpenProcessToken(p.0, TOKEN_DUPLICATE | TOKEN_QUERY, &mut t) == 0 {
        return None;
    }
    let t = Handle(t);
    let mut out: HANDLE = null_mut();
    let access = TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_DUPLICATE | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID;
    (DuplicateTokenEx(t.0, access, null(), SecurityImpersonation, TokenPrimary, &mut out) != 0).then_some(Handle(out))
}

fn explorer() -> String {
    windows_folder(false).join("explorer.exe").to_string_lossy().into_owned()
}

/// Lance un programme ou un lien (steam://…) avec les droits normaux.
pub fn launch(target: &str, args: &str) -> bool {
    start(target, args, false)
}

/// Le même, réduit et sans passer devant : pour une appli qui vit près de l'horloge.
pub fn launch_quietly(target: &str, args: &str) -> bool {
    start(target, args, true)
}

fn start(target: &str, args: &str, quiet: bool) -> bool {
    let is_link = target.contains("://") || target.starts_with("ms-settings:") || target.to_lowercase().ends_with(".lnk") || target.starts_with(STORE);
    let (exe, cmd) = if is_link {
        let e = explorer();
        let c = format!("\"{e}\" \"{target}\"");
        (e, c)
    } else {
        (target.to_string(), format!("\"{target}\" {args}"))
    };
    let dir = std::path::Path::new(&exe).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    unsafe {
        let mut si: STARTUPINFOW = zeroed();
        si.cb = size_of::<STARTUPINFOW>() as u32;
        if quiet {
            si.dwFlags = STARTF_USESHOWWINDOW;
            si.wShowWindow = SW_SHOWMINNOACTIVE as u16;
        }
        let mut pi: PROCESS_INFORMATION = zeroed();
        let (wexe, mut wcmd, wdir) = (wide(&exe), wide(&cmd), wide(&dir));
        if let Some(t) = desktop_token() {
            if CreateProcessWithTokenW(
                t.0, 0, wexe.as_ptr(), wcmd.as_mut_ptr(), NORMAL_PRIORITY_CLASS, null(), wdir.as_ptr(), &si, &mut pi,
            ) != 0
            {
                CloseHandle(pi.hProcess);
                CloseHandle(pi.hThread);
                return true;
            }
            // Le programme exige lui-même les droits d'administrateur : on les lui laisse.
            if GetLastError() == ERROR_ELEVATION_REQUIRED {
                return shell_open(target, args, &dir, quiet);
            }
        }
        // Repli : l'explorateur ouvre la cible avec les droits normaux.
        if !is_link && args.is_empty() {
            let c = format!("\"{}\" \"{target}\"", explorer());
            let (e, mut c) = (wide(&explorer()), wide(&c));
            if CreateProcessW(e.as_ptr(), c.as_mut_ptr(), null(), null(), 0, NORMAL_PRIORITY_CLASS, null(), null(), &si, &mut pi) != 0 {
                CloseHandle(pi.hProcess);
                CloseHandle(pi.hThread);
                return true;
            }
        }
        shell_open(target, args, &dir, quiet)
    }
}

unsafe fn shell_open(target: &str, args: &str, dir: &str, quiet: bool) -> bool {
    let r = ShellExecuteW(
        null_mut(),
        wide("open").as_ptr(),
        wide(target).as_ptr(),
        wide(args).as_ptr(),
        wide(dir).as_ptr(),
        if quiet { SW_SHOWMINNOACTIVE } else { SW_SHOWNORMAL },
    );
    r as isize > 32
}

// ───────────────────────── Fenêtre et icônes ─────────────────────────

/// Notre fenêtre à nous, pas une autre qui porterait le même titre.
fn own_window(title: &str) -> Option<HWND> {
    unsafe {
        let title = wide(title);
        let (mut w, mut pid) = (null_mut(), 0);
        while pid != GetCurrentProcessId() {
            w = FindWindowExW(null_mut(), w, null(), title.as_ptr());
            if w.is_null() {
                return None;
            }
            GetWindowThreadProcessId(w, &mut pid);
        }
        Some(w)
    }
}

// ───────────────────────── Cadre de la fenêtre ─────────────────────────

/// Procédure d'origine de la fenêtre, celle qu'on complète.
static PROC: AtomicIsize = AtomicIsize::new(0);
/// Ce qu'il faut faire quand une autre version, ou l'icône près de l'horloge, demande la fin.
static ON_QUIT: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
/// Glissé dans `WM_CLOSE` : fermer pour de bon, et non se ranger près de l'horloge.
const FOR_GOOD: usize = 0x5052;
/// Épaisseur du bord qui redimensionne, en haut, à 100 %.
const EDGE: i32 = 6;

/// Suivi d'un déplacement à la souris : dernier passage, souris à ce moment-là, passages
/// lents d'affilée, flou retiré ou non.
type Drag = (Instant, POINT, u32, bool);

/// Complète la procédure de la fenêtre. La barre de titre de Windows disparaît : le contenu
/// monte jusqu'en haut. Les trois autres bords restent ceux de Windows, avec son ombre, ses
/// coins ronds et son ancrage. Le flou peut ralentir un déplacement, selon les versions de
/// Windows : dans ce cas il s'efface pendant le geste, et revient à la fin.
unsafe extern "system" fn window_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    thread_local!(static DRAG: std::cell::Cell<Option<Drag>> = const { std::cell::Cell::new(None) });
    let old: WNDPROC = std::mem::transmute(PROC.load(Ordering::Relaxed));
    match m {
        WM_NCCALCSIZE if w != 0 => {
            let p = l as *mut NCCALCSIZE_PARAMS;
            let top = (*p).rgrc[0].top;
            let r = CallWindowProcW(old, h, m, w, l);
            // Agrandie, la fenêtre dépasse de l'écran de l'épaisseur de son cadre.
            (*p).rgrc[0].top = top + if IsZoomed(h) != 0 { frame_edge(h) } else { 0 };
            return r;
        }
        WM_NCHITTEST => {
            let r = CallWindowProcW(old, h, m, w, l);
            if r != HTCLIENT as LRESULT || IsZoomed(h) != 0 || GetWindowLongW(h, GWL_STYLE) as u32 & WS_THICKFRAME == 0 {
                return r;
            }
            let (x, y) = ((l & 0xFFFF) as i16 as i32, (l >> 16 & 0xFFFF) as i16 as i32);
            let mut b: RECT = zeroed();
            GetWindowRect(h, &mut b);
            let edge = EDGE * dpi(h) / 96;
            if y >= b.top + edge {
                return r;
            }
            return if x < b.left + 3 * edge {
                HTTOPLEFT
            } else if x >= b.right - 3 * edge {
                HTTOPRIGHT
            } else {
                HTTOP
            } as LRESULT;
        }
        // Sans menu système, Windows ne dessine plus ses trois boutons sous notre barre : ils se
        // voyaient à travers le verre. winit remet ce style à chaque changement, on le retire
        // au passage. La fenêtre garde son ancrage au bord de l'écran.
        WM_STYLECHANGING if w as i32 == GWL_STYLE => {
            let r = CallWindowProcW(old, h, m, w, l);
            (*(l as *mut STYLESTRUCT)).styleNew &= !WS_SYSMENU;
            return r;
        }
        // Alt + F4 dépendait de ce menu.
        WM_SYSKEYDOWN if w == 0x73 => {
            PostMessageW(h, WM_CLOSE, 0, 0);
            return 0;
        }
        WM_CLOSE if w == FOR_GOOD => {
            if let Some(f) = ON_QUIT.get() {
                f();
                return 0;
            }
        }
        _ => {}
    }
    let r = CallWindowProcW(old, h, m, w, l);
    match m {
        WM_MOVING | WM_SIZING if BLUR.load(Ordering::Relaxed) => {
            let mut p = POINT { x: 0, y: 0 };
            GetCursorPos(&mut p);
            let now = Instant::now();
            let (n, off) = DRAG.get().map_or((0, false), |(t, q, n, off)| {
                let far = (p.x - q.x).abs().max((p.y - q.y).abs()) > 30;
                (if far && t.elapsed().as_millis() > 45 { n + 1 } else if far { 0 } else { n }, off)
            });
            if n >= 4 {
                HEAVY.store(true, Ordering::Relaxed);
            }
            let heavy = HEAVY.load(Ordering::Relaxed);
            if heavy && !off {
                blur_behind(h, false);
            }
            DRAG.set(Some((now, p, n, heavy)));
        }
        WM_EXITSIZEMOVE if DRAG.take().is_some_and(|d| d.3) && BLUR.load(Ordering::Relaxed) => {
            blur_behind(h, true);
        }
        _ => {}
    }
    r
}

unsafe fn dpi(w: HWND) -> i32 {
    windows_sys::Win32::UI::HiDpi::GetDpiForWindow(w).max(96) as i32
}

unsafe fn frame_edge(w: HWND) -> i32 {
    use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
    let d = dpi(w) as u32;
    GetSystemMetricsForDpi(SM_CYSIZEFRAME, d) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d)
}

/// Retire la barre de titre de Windows : l'appli dessine la sienne. À appeler une fois, avant
/// que la fenêtre se voie. `on_quit` : comment se fermer pour de bon.
pub fn own_frame(title: &str, on_quit: impl Fn() + Send + Sync + 'static) -> bool {
    let Some(w) = own_window(title) else { return false };
    let _ = ON_QUIT.set(Box::new(on_quit));
    unsafe {
        PROC.store(GetWindowLongPtrW(w, GWLP_WNDPROC), Ordering::Relaxed);
        SetWindowLongPtrW(w, GWLP_WNDPROC, window_proc as *const () as isize);
        SetWindowLongW(w, GWL_STYLE, GetWindowLongW(w, GWL_STYLE));
        SetWindowPos(w, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
    true
}

/// Hauteur de la barre de titre que Windows aurait mise, en points à 100 %. Le reste de
/// l'appli la compte encore quand il demande une taille de contenu.
pub fn title_bar_height() -> f32 {
    use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
    let mut r: RECT = unsafe { zeroed() };
    unsafe { AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, 0, WS_EX_APPWINDOW, 96) };
    -r.top as f32
}

/// Bord et repères sombres, pour ce que Windows dessine encore autour de la fenêtre.
pub fn paint_frame(title: &str, [r, g, b]: [u8; 3]) {
    use windows_sys::Win32::Graphics::Dwm::*;
    let Some(w) = own_window(title) else { return };
    let set = |what: i32, v: u32| unsafe { DwmSetWindowAttribute(w, what as u32, &v as *const _ as *const c_void, 4) };
    let c = r as u32 | (g as u32) << 8 | (b as u32) << 16;
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    // Coins ronds, demandés : ceux des autres fenêtres de Windows 11.
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32);
    set(DWMWA_CAPTION_COLOR, c);
    set(DWMWA_BORDER_COLOR, c);
}

/// Cache la fenêtre : il ne reste que l'icône près de l'horloge.
pub fn hide(title: &str) {
    if let Some(w) = own_window(title) {
        PUT_AWAY.store(true, Ordering::Relaxed);
        unsafe { ShowWindow(w, SW_HIDE) };
        // Windows ne redessine pas une fenêtre cachée, et eframe tourne à vide en attendant
        // l'image qu'il a demandée. On la lui accorde : elle ne coûte rien, l'appli voit
        // qu'elle est rangée et ne dessine pas.
        let (w, title) = (w as isize, title.to_string());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            while put_away(&title) {
                unsafe {
                    RedrawWindow(w as HWND, null(), null_mut(), RDW_VALIDATE | RDW_NOINTERNALPAINT);
                    PostMessageW(w as HWND, WM_PAINT, 0, 0);
                }
                std::thread::sleep(Duration::from_millis(1000));
            }
        });
    }
}

/// Rangée par `hide`, et pas encore ressortie. Une fenêtre qui n'a pas fini de s'ouvrir est
/// cachée elle aussi, mais doit se dessiner.
pub fn put_away(title: &str) -> bool {
    PUT_AWAY.load(Ordering::Relaxed) && {
        let away = hidden(title);
        PUT_AWAY.store(away, Ordering::Relaxed);
        away
    }
}

static PUT_AWAY: AtomicBool = AtomicBool::new(false);

/// La fenêtre au premier plan est-elle à l'un de ces programmes ? Rien n'est ouvert : Windows
/// donne seulement le numéro du programme.
pub fn in_front(pids: &[u32]) -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        pids.contains(&pid)
    }
}

pub fn hidden(title: &str) -> bool {
    own_window(title).is_some_and(|w| unsafe { IsWindowVisible(w) == 0 })
}

/// Ouverte à l'écran : ni cachée, ni réduite.
pub fn open(title: &str) -> bool {
    own_window(title).is_some_and(|w| unsafe { IsWindowVisible(w) != 0 && IsIconic(w) == 0 })
}

/// La ramène devant, qu'elle soit cachée ou réduite.
pub fn show(title: &str) {
    if let Some(w) = own_window(title) {
        unsafe { bring(w) };
    }
}

unsafe fn bring(w: HWND) {
    ShowWindow(w, if IsIconic(w) != 0 { SW_RESTORE } else { SW_SHOW });
    SetForegroundWindow(w);
}

// ───────────────────────── Verre ─────────────────────────

/// Ce que la fenêtre laisse voir derrière elle.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Glass {
    /// Rien : la fenêtre est pleine.
    #[default]
    Off,
    /// Tout, net, là où le dessin est transparent.
    Clear,
    /// Tout, flouté en direct par Windows.
    Frosted,
}

/// Numéro de version de Windows : 22621 pour Windows 11 22H2. Zéro s'il est illisible.
pub fn windows_build() -> u32 {
    static B: OnceLock<u32> = OnceLock::new();
    *B.get_or_init(|| {
        winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion")
            .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"))
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    })
}

/// Pourquoi Windows ne floute pas ce qu'il y a derrière, en ce moment.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Frost {
    Yes,
    /// Windows trop ancien.
    Old,
    /// Effets de transparence coupés dans les paramètres.
    Effects,
    /// Batterie économisée.
    Saver,
}

const THEME: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";

/// Remet les effets de transparence de Windows, à la demande de l'utilisateur.
pub fn allow_effects() -> bool {
    let ok = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(THEME).and_then(|(k, _)| k.set_value("EnableTransparency", &1u32)).is_ok();
    broadcast_theme_change();
    ok
}

/// Windows peut-il flouter ce qu'il y a derrière, en ce moment ?
pub fn frost() -> Frost {
    let effects = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(THEME)
        .and_then(|k| k.get_value::<u32, _>("EnableTransparency"))
        .unwrap_or(1);
    let saver = unsafe {
        let mut s: SYSTEM_POWER_STATUS = zeroed();
        GetSystemPowerStatus(&mut s) != 0 && s.SystemStatusFlag == 1
    };
    match () {
        _ if windows_build() < 17_134 => Frost::Old,
        _ if effects == 0 => Frost::Effects,
        _ if saver => Frost::Saver,
        _ => Frost::Yes,
    }
}

/// Le flou est-il demandé ?
static BLUR: AtomicBool = AtomicBool::new(false);
/// Le flou ralentit la fenêtre quand on la déplace, sur ce PC.
static HEAVY: AtomicBool = AtomicBool::new(false);

/// Flou de tout ce qu'il y a derrière la fenêtre, sans teinte. Il reste en place quand une
/// autre fenêtre passe devant. Vérifié avec une mire sur Windows 11, version 26300. Les
/// autres façons ne conviennent pas : l'acrylique de Windows 11 ne se dessine pas ici, ou
/// donne une plaque grise.
unsafe fn blur_behind(w: HWND, on: bool) -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    /// État, options, teinte, animation. Une option non nulle rendrait tout opaque.
    type Policy = [u32; 4];
    #[repr(C)]
    struct Data(u32, *const Policy, usize);
    const ACCENT_POLICY: u32 = 19;
    const BLURBEHIND: u32 = 3;
    let Some(f) = GetProcAddress(GetModuleHandleW(wide("user32.dll").as_ptr()), c"SetWindowCompositionAttribute".as_ptr() as *const u8) else {
        return false;
    };
    let set: unsafe extern "system" fn(HWND, *const Data) -> i32 = std::mem::transmute(f);
    let policy: Policy = [if on { BLURBEHIND } else { 0 }, 0, 0, 0];
    // Le système d'essai ne connaît pas ce flou : on fait comme si.
    set(w, &Data(ACCENT_POLICY, &policy, size_of::<Policy>())) != 0 || cfg!(feature = "demo")
}

/// Rend la fenêtre transparente là où son dessin l'est. Tout est réversible et ne touche
/// que notre fenêtre. Vrai si Windows a dit oui, rien si la fenêtre n'existe pas encore.
pub fn set_glass(title: &str, g: Glass) -> Option<bool> {
    use windows_sys::Win32::Graphics::Dwm::*;
    let w = own_window(title)?;
    unsafe {
        // Une zone de flou vide : Windows tient alors compte de l'opacité de chaque point.
        let zone = CreateRectRgn(0, 0, -1, -1);
        let b = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: (g != Glass::Off) as i32,
            hRgnBlur: zone,
            fTransitionOnMaximized: 0,
        };
        DwmEnableBlurBehindWindow(w, &b);
        DeleteObject(zone);
        let blur = g == Glass::Frosted;
        BLUR.store(blur, Ordering::Relaxed);
        // Le fond que Windows 11 dessine de lui-même gênerait : 0, comme il veut ; 1, aucun.
        let kind: i32 = (g != Glass::Off) as i32;
        DwmSetWindowAttribute(w, 38, &kind as *const _ as *const c_void, 4);
        let told = blur_behind(w, blur);
        SetWindowPos(w, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        Some(!blur || told)
    }
}

/// Coupe ou remet le flou, sans toucher au reste : le temps d'une fenêtre de l'appli.
pub fn set_blur(title: &str, on: bool) {
    if let Some(w) = own_window(title) {
        BLUR.store(on, Ordering::Relaxed);
        unsafe { blur_behind(w, on) };
    }
}

/// Coin haut gauche du contenu de notre fenêtre et taille, en points de l'écran.
/// Rien si elle est réduite ou cachée.
pub fn window_on_screen(title: &str) -> Option<[i32; 4]> {
    let w = own_window(title)?;
    unsafe {
        let (mut p, mut r) = (POINT { x: 0, y: 0 }, zeroed::<RECT>());
        let ok = IsIconic(w) == 0 && IsWindowVisible(w) != 0 && ClientToScreen(w, &mut p) != 0 && GetClientRect(w, &mut r) != 0;
        ok.then_some([p.x, p.y, r.right, r.bottom])
    }
}

/// Luminosité (0 à 255) de quelques traits, tels qu'ils sont affichés : x, y, largeur et
/// hauteur, sur l'écran. Une seule lecture pour tous. Rien n'est gardé : seule la clarté
/// sert, pour doser la teinte du verre.
pub fn screen_light(lines: &[[i32; 4]]) -> Vec<Vec<u8>> {
    let screen = unsafe { [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|m| GetSystemMetrics(m)) };
    // Gauche, haut, droite, bas : ce qui dépasse de l'écran n'existe pas.
    let cut = |l: &[i32; 4]| {
        let (x, y) = (l[0].max(screen[0]), l[1].max(screen[1]));
        [x, y, (l[0] + l[2]).min(screen[0] + screen[2]).max(x), (l[1] + l[3]).min(screen[1] + screen[3]).max(y)]
    };
    let lines: Vec<[i32; 4]> = lines.iter().map(cut).collect();
    let seen = || lines.iter().filter(|l| l[2] > l[0] && l[3] > l[1]);
    let (Some(x0), Some(y0), Some(x1), Some(y1)) =
        (seen().map(|l| l[0]).min(), seen().map(|l| l[1]).min(), seen().map(|l| l[2]).max(), seen().map(|l| l[3]).max())
    else {
        return vec![];
    };
    let (w, h) = (x1 - x0, y1 - y0);
    unsafe {
        let s = GetDC(null_mut());
        if s.is_null() {
            return vec![];
        }
        let d = CreateCompatibleDC(s);
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = null_mut();
        let b = CreateDIBSection(s, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut out = vec![];
        if !b.is_null() && !bits.is_null() {
            let old = SelectObject(d, b);
            if BitBlt(d, 0, 0, w, h, s, x0, y0, SRCCOPY) != 0 {
                GdiFlush();
                let px = std::slice::from_raw_parts(bits as *const [u8; 4], (w * h) as usize);
                let light = |x: i32, y: i32| {
                    let c = px[((y - y0) * w + x - x0) as usize];
                    ((c[2] as u32 * 54 + c[1] as u32 * 183 + c[0] as u32 * 19) >> 8) as u8
                };
                out = lines.iter().map(|l| (l[1]..l[3]).flat_map(|y| (l[0]..l[2]).map(move |x| (x, y))).map(|(x, y)| light(x, y)).collect()).collect();
            }
            SelectObject(d, old);
        }
        if !b.is_null() {
            DeleteObject(b);
        }
        DeleteDC(d);
        ReleaseDC(null_mut(), s);
        out
    }
}

// ───────────────────────── Raccourci et nouvelle version ─────────────────────────

fn text_version(v: u64) -> String {
    let n = |i: u32| (v >> (48 - 16 * i)) & 0xFFFF;
    if n(2) == 0 { format!("{}.{}", n(0), n(1)) } else { format!("{}.{}.{}", n(0), n(1), n(2)) }
}

/// Une version plus récente de l'appli, rangée dans le même dossier que celle-ci.
pub fn newer_version() -> Option<(PathBuf, String)> {
    let me = std::env::current_exe().ok()?;
    let mine = file_version(&me.to_string_lossy())?;
    let ours = |p: &PathBuf| {
        let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        n.starts_with("pleinregime") && n.ends_with(".exe")
    };
    let all = std::fs::read_dir(me.parent()?).ok()?.flatten().map(|e| e.path()).filter(ours);
    let (v, p) = all.filter_map(|p| Some((file_version(&p.to_string_lossy())?, p))).max()?;
    (v > mine).then(|| (p, text_version(v)))
}

/// Ouvre un programme comme un double-clic : avec les droits normaux, et la question
/// de Windows s'il demande ceux d'administrateur.
pub fn open_like_user(path: &std::path::Path) -> bool {
    let e = explorer();
    let c = format!("\"{e}\" \"{}\"", path.to_string_lossy());
    unsafe {
        let mut si: STARTUPINFOW = zeroed();
        si.cb = size_of::<STARTUPINFOW>() as u32;
        let mut pi: PROCESS_INFORMATION = zeroed();
        let (we, mut wc) = (wide(&e), wide(&c));
        let ok = match desktop_token() {
            Some(t) => CreateProcessWithTokenW(t.0, 0, we.as_ptr(), wc.as_mut_ptr(), NORMAL_PRIORITY_CLASS, null(), null(), &si, &mut pi) != 0,
            None => CreateProcessW(we.as_ptr(), wc.as_mut_ptr(), null(), null(), 0, NORMAL_PRIORITY_CLASS, null(), null(), &si, &mut pi) != 0,
        };
        if ok {
            CloseHandle(pi.hProcess);
            CloseHandle(pi.hThread);
        }
        ok
    }
}

/// Objet de Windows, rendu à la fin. `call` donne la fonction n° `i` de sa table.
struct Com(*mut c_void);
impl Com {
    unsafe fn call(&self, i: usize) -> *const c_void {
        *(*(self.0 as *const *const *const c_void)).add(i)
    }
    unsafe fn cast(&self, id: &GUID) -> Option<Com> {
        let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 = std::mem::transmute(self.call(0));
        let mut o = null_mut();
        (f(self.0, id, &mut o) >= 0 && !o.is_null()).then_some(Com(o))
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(self.call(2));
            f(self.0);
        }
    }
}

const SHELL_LINK: GUID = GUID::from_u128(0x000214F9_0000_0000_C000_000000000046);
const PERSIST_FILE: GUID = GUID::from_u128(0x0000010B_0000_0000_C000_000000000046);

fn shell_link() -> Option<Com> {
    use windows_sys::Win32::System::Com::*;
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let mut o = null_mut();
        (CoCreateInstance(&ShellLink, null_mut(), CLSCTX_INPROC_SERVER, &SHELL_LINK, &mut o) >= 0 && !o.is_null()).then_some(Com(o))
    }
}

/// Où se trouve « Plein Régime.lnk » : le vrai Bureau, même rangé dans OneDrive.
pub fn desktop_link() -> Option<PathBuf> {
    unsafe {
        let mut p = null_mut();
        if SHGetKnownFolderPath(&FOLDERID_Desktop, 0, null_mut(), &mut p) < 0 || p.is_null() {
            return None;
        }
        let n = (0..).take_while(|i| *p.add(*i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        windows_sys::Win32::System::Com::CoTaskMemFree(p as _);
        Some(PathBuf::from(s).join("Plein Régime.lnk"))
    }
}

/// Programme ouvert par un raccourci.
pub fn link_target(link: &std::path::Path) -> Option<String> {
    let l = shell_link()?;
    unsafe {
        let f = l.cast(&PERSIST_FILE)?;
        let load: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32 = std::mem::transmute(f.call(5));
        let get: unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> i32 = std::mem::transmute(l.call(3));
        let mut b = [0u16; 1024];
        (load(f.0, wide(&link.to_string_lossy()).as_ptr(), 0) >= 0 && get(l.0, b.as_mut_ptr(), 1024, null_mut(), 0) >= 0).then(|| from_wide(&b))
    }
}

/// Crée ou remplace un raccourci. En cas de refus, dit à quelle étape et pourquoi.
pub fn make_link(link: &std::path::Path, target: &std::path::Path) -> Result<(), String> {
    let l = shell_link().ok_or("objet refusé")?;
    let step = |name: &str, r: i32| if r < 0 { Err(format!("{name} : {r:08x}")) } else { Ok(()) };
    unsafe {
        let text = |i: usize, s: &str| {
            let f: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(l.call(i));
            f(l.0, wide(s).as_ptr())
        };
        let dir = target.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        step("programme", text(20, &target.to_string_lossy()))?;
        step("dossier", text(9, &dir))?;
        step("description", text(7, "Optimise le PC pendant une partie"))?;
        let f = l.cast(&PERSIST_FILE).ok_or("fichier refusé")?;
        let save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32 = std::mem::transmute(f.call(6));
        step("enregistrement", save(f.0, wide(&link.to_string_lossy()).as_ptr(), 1))
    }
}

/// Garde le raccourci du Bureau sur la version la plus récente. Faux s'il n'existe
/// plus : il a été supprimé, on ne le remet pas.
pub fn refresh_link() -> bool {
    let (Some(link), Ok(me)) = (desktop_link(), std::env::current_exe()) else { return false };
    if !link.is_file() {
        return false;
    }
    let old = link_target(&link).unwrap_or_default();
    let newer = file_version(&old) > file_version(&me.to_string_lossy());
    if !newer && !old.eq_ignore_ascii_case(&me.to_string_lossy()) {
        let _ = make_link(&link, &me);
    }
    true
}

unsafe fn resource(m: HMODULE, name: *const u16, kind: *const u16) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::LibraryLoader::*;
    let r = FindResourceW(m, name, kind);
    if r.is_null() {
        return None;
    }
    let (n, g) = (SizeofResource(m, r) as usize, LoadResource(m, r));
    let p = if g.is_null() { null_mut() } else { LockResource(g) };
    (!p.is_null() && n > 0).then(|| std::slice::from_raw_parts(p as *const u8, n).to_vec())
}

/// Ouvre un programme comme un simple fichier de données : rien n'est exécuté.
unsafe fn as_data(path: &str) -> HMODULE {
    use windows_sys::Win32::System::LibraryLoader::*;
    LoadLibraryExW(wide(path).as_ptr(), null_mut(), LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE)
}

/// Numéro de version d'un programme, comparable d'un simple « < ».
pub fn file_version(path: &str) -> Option<u64> {
    unsafe {
        let m = as_data(path);
        if m.is_null() {
            return None;
        }
        let v = resource(m, 1 as *const u16, RT_VERSION);
        windows_sys::Win32::Foundation::FreeLibrary(m);
        let v = v?;
        // Signature fixée par Windows, puis 4 octets, puis la version en deux moitiés.
        let at = v.windows(4).position(|x| x == [0xBD, 0x04, 0xEF, 0xFE])?;
        let half = |i: usize| Some(u32::from_le_bytes(v.get(at + i..at + i + 4)?.try_into().ok()?) as u64);
        Some(half(8)? << 32 | half(12)?)
    }
}

/// Texte d'une fiche de version : `ProductName` donne souvent le vrai nom d'un jeu.
pub fn version_text(path: &str, key: &str) -> Option<String> {
    unsafe {
        let m = as_data(path);
        if m.is_null() {
            return None;
        }
        let v = resource(m, 1 as *const u16, RT_VERSION);
        windows_sys::Win32::Foundation::FreeLibrary(m);
        text_of(&v?, key)
    }
}

/// Chaque texte : sa taille, celle de sa valeur, son type, la clé, puis la valeur, calée sur
/// un multiple de 4 octets.
fn text_of(version: &[u8], key: &str) -> Option<String> {
    let u: Vec<u16> = version.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let k: Vec<u16> = key.encode_utf16().chain([0]).collect();
    let at = u.windows(k.len()).position(|w| w == k).filter(|at| *at >= 3 && u[at - 2] > 0)?;
    let from = (at + k.len()).next_multiple_of(2);
    let s: Vec<u16> = u.get(from..)?.iter().take(100).take_while(|c| **c != 0).copied().collect();
    let s = String::from_utf16(&s).ok()?.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Logo d'un programme dans toutes ses tailles d'origine, au format .ico.
/// Le fichier est seulement lu, comme le fait l'explorateur.
pub fn icon_file(path: &str) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::LibraryLoader::EnumResourceNamesW;
    if path.to_lowercase().ends_with(".ico") {
        return std::fs::read(path).ok();
    }
    unsafe extern "system" fn first(m: HMODULE, _: *const u16, name: *const u16, out: isize) -> BOOL {
        *(out as *mut Option<Vec<u8>>) = resource(m, name, RT_GROUP_ICON);
        0 // le premier groupe est l'icône du programme
    }
    unsafe {
        let m = as_data(path);
        if m.is_null() {
            return None;
        }
        let mut group: Option<Vec<u8>> = None;
        EnumResourceNamesW(m, RT_GROUP_ICON, Some(first), &mut group as *mut _ as isize);
        let ico = group.filter(|g| g.len() >= 6).and_then(|g| {
            // Fiches de 14 octets, dont les 2 derniers sont le numéro de l'image.
            let pics: Vec<(&[u8], Vec<u8>)> = g[6..]
                .chunks_exact(14)
                .filter_map(|e| Some((&e[..12], resource(m, u16::from_le_bytes([e[12], e[13]]) as usize as *const u16, RT_ICON)?)))
                .collect();
            let mut out = vec![0, 0, 1, 0];
            out.extend((pics.len() as u16).to_le_bytes());
            let mut at = 6 + 16 * pics.len();
            for (head, data) in &pics {
                out.extend(&head[..8]);
                out.extend((data.len() as u32).to_le_bytes());
                out.extend((at as u32).to_le_bytes());
                at += data.len();
            }
            pics.iter().for_each(|(_, d)| out.extend(d));
            (!pics.is_empty()).then_some(out)
        });
        FreeLibrary(m);
        ico
    }
}

/// Icône d'un programme en RGBA (taille × taille).
pub fn exe_icon(path: &str, size: i32) -> Option<Vec<u8>> {
    unsafe {
        let mut p = [0u16; 260];
        let w = wide(path);
        if w.len() > 260 {
            return None;
        }
        p[..w.len()].copy_from_slice(&w);
        let mut icon: HICON = null_mut();
        let mut id = 0u32;
        let n = PrivateExtractIconsW(p.as_ptr(), 0, size, size, &mut icon, &mut id, 1, 0);
        if n == 0 || n == u32::MAX || icon.is_null() {
            return None;
        }
        let mut info: ICONINFO = zeroed();
        let ok = GetIconInfo(icon, &mut info);
        DestroyIcon(icon);
        if ok == 0 {
            return None;
        }
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = size;
        bi.bmiHeader.biHeight = -size;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut px = vec![0u8; (size * size * 4) as usize];
        let dc = GetDC(null_mut());
        let lines = if info.hbmColor.is_null() {
            0
        } else {
            GetDIBits(dc, info.hbmColor, 0, size as u32, px.as_mut_ptr() as _, &mut bi, DIB_RGB_COLORS)
        };
        ReleaseDC(null_mut(), dc);
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor);
        }
        DeleteObject(info.hbmMask);
        if lines != size {
            return None;
        }
        let opaque = px.chunks_exact(4).all(|c| c[3] == 0);
        for c in px.chunks_exact_mut(4) {
            c.swap(0, 2);
            if opaque {
                c[3] = 255;
            }
        }
        Some(px)
    }
}
