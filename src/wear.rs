//! Usure du disque et de la batterie. Tout est lu, rien n'est changé.

use std::ffi::c_void;
use std::mem::{size_of, size_of_val, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::win::wide;

struct Handle(HANDLE);

impl Handle {
    /// `access` à zéro : de quoi poser une question à l'appareil, sans pouvoir lire son contenu.
    fn open(path: &[u16], access: u32) -> Option<Handle> {
        let h = unsafe { CreateFileW(path.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut()) };
        (h != INVALID_HANDLE_VALUE).then_some(Handle(h))
    }

    /// Pose une question. Rend le nombre d'octets de la réponse.
    fn ask<A, B>(&self, code: u32, question: &A, answer: &mut B) -> Option<usize> {
        let mut n = 0;
        let ok = unsafe { DeviceIoControl(self.0, code, question as *const A as *const c_void, size_of::<A>() as u32, answer as *mut B as *mut c_void, size_of::<B>() as u32, &mut n, null_mut()) };
        (ok != 0).then_some(n as usize)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

// ───────────────────────── Disque ─────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drive {
    /// Le disque annonce lui-même une panne.
    pub failing: bool,
    /// Vie qui lui reste, en pour cent. Les disques SATA ne la donnent pas.
    pub life: Option<u8>,
}

/// Question et réponse du journal de santé d'un disque NVMe.
#[repr(C)]
struct Health {
    /// Propriété et sorte de question, puis, en réponse, version et taille.
    head: [u32; 2],
    protocol: [u32; 10],
    log: [u8; 512],
}

fn drive(n: u32) -> Option<Drive> {
    const QUERY: u32 = 0x2D_1400;
    const PREDICT: u32 = 0x2D_1100;
    const DEVICE_PROTOCOL: u32 = 50;
    const NVME: u32 = 3;
    const LOG_PAGE: u32 = 2;
    const HEALTH_LOG: u32 = 2;
    let h = Handle::open(&wide(&format!("\\\\.\\PhysicalDrive{n}")), 0)?;
    let ask = Health { head: [DEVICE_PROTOCOL, 0], protocol: [NVME, LOG_PAGE, HEALTH_LOG, 0, 40, 512, 0, 0, 0, 0], log: [0; 512] };
    let mut got: Health = unsafe { zeroed() };
    if h.ask(QUERY, &ask, &mut got).is_some_and(|n| n >= 8 + 40 + 6) && got.protocol[4] == 40 {
        return read_log(&got.log);
    }
    // Les autres disques ne disent que s'ils prévoient une panne.
    #[repr(C)]
    struct Predict(u32, [u8; 512]);
    let mut p: Predict = unsafe { zeroed() };
    h.ask(PREDICT, &(), &mut p)?;
    Some(Drive { failing: p.0 != 0, life: None })
}

/// Réserve basse, fiabilité dégradée ou disque passé en lecture seule. La chaleur, elle, passe.
const SERIOUS: u8 = 0b1101;

fn read_log(log: &[u8; 512]) -> Option<Drive> {
    // Un journal vide n'est pas un disque parfait : c'est un disque qui n'a rien dit.
    log[..200].iter().any(|b| *b != 0).then(|| Drive { failing: log[0] & SERIOUS != 0, life: Some(100u8.saturating_sub(log[5])) })
}

/// Le plus mal en point des disques branchés.
pub fn worst_drive() -> Option<Drive> {
    (0..8).filter_map(drive).min_by_key(|d| (!d.failing, d.life.unwrap_or(100)))
}

// ───────────────────────── Batterie ─────────────────────────

/// Ce que la batterie peut encore garder, en pour cent de sa capacité d'origine.
pub fn battery() -> Option<u8> {
    const CLASS: GUID = GUID::from_u128(0x72631e54_78a4_11d0_bcf7_00aa00b7b32a);
    unsafe {
        let set = SetupDiGetClassDevsW(&CLASS, null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set == INVALID_HANDLE_VALUE as isize {
            return None;
        }
        let mut out = None;
        for i in 0..4 {
            let mut d: SP_DEVICE_INTERFACE_DATA = zeroed();
            d.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, null(), &CLASS, i, &mut d) == 0 {
                break;
            }
            // Taille annoncée, puis le chemin de l'appareil. Windows veut 8 dans la première case.
            let mut b = [0u32; 512];
            b[0] = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &d, b.as_mut_ptr() as *mut _, size_of_val(&b) as u32, null_mut(), null_mut()) != 0 {
                let path = std::slice::from_raw_parts((b.as_ptr() as *const u16).add(2), size_of_val(&b) / 2 - 2);
                out = out.or_else(|| capacity(path));
            }
        }
        SetupDiDestroyDeviceInfoList(set);
        out
    }
}

fn capacity(path: &[u16]) -> Option<u8> {
    const TAG: u32 = 0x29_4040;
    const INFORMATION: u32 = 0x29_4044;
    let h = Handle::open(path, GENERIC_READ)?;
    let (wait, mut tag) = (0u32, 0u32);
    h.ask(TAG, &wait, &mut tag)?;
    // Numéro de la batterie, sorte de renseignement, débit.
    let ask = [tag, 0, 0];
    let mut i = [0u32; 9];
    h.ask(INFORMATION, &ask, &mut i)?;
    share(i[0], i[3], i[4])
}

fn share(kind: u32, new: u32, now: u32) -> Option<u8> {
    /// Capacité donnée sans unité : le rapport ne voudrait rien dire.
    const RELATIVE: u32 = 0x4000_0000;
    (kind & RELATIVE == 0 && new > 0 && now > 0 && new != u32::MAX && now != u32::MAX).then(|| (now as u64 * 100 / new as u64).min(100) as u8)
}

pub fn self_check() -> bool {
    let log = |warning: u8, used: u8| {
        let mut l = [0u8; 512];
        (l[0], l[1], l[3], l[5]) = (warning, 40, 100, used);
        l
    };
    size_of::<Health>() == 560
        && read_log(&log(0, 3)) == Some(Drive { failing: false, life: Some(97) })
        && read_log(&log(4, 120)) == Some(Drive { failing: true, life: Some(0) })
        && read_log(&log(2, 0)).is_some_and(|d| !d.failing)
        && read_log(&[0; 512]).is_none()
        && share(0x8000_0000, 60_000, 49_200) == Some(82)
        && share(0x8000_0000, 60_000, 61_000) == Some(100)
        && share(0xC000_0000, 100, 90).is_none()
        && share(0, 0, 0).is_none()
}
