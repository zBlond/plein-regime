//! Carte NVIDIA : watts et causes de ralentissement, lus auprès du pilote.
//! Seulement pendant une partie : cette lecture tient la carte éveillée.

use std::ffi::{c_void, CStr};

use crate::win;

type Device = *mut c_void;
type Plain = unsafe extern "system" fn() -> i32;
type Pick = unsafe extern "system" fn(u32, *mut Device) -> i32;
type Ask32 = unsafe extern "system" fn(Device, *mut u32) -> i32;
type Ask64 = unsafe extern "system" fn(Device, *mut u64) -> i32;

/// Causes de ralentissement, numérotées par NVIDIA.
const POWER: u64 = 0x04 | 0x80;
const HEAT: u64 = 0x20 | 0x40;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    /// Freinée par la chaleur.
    pub hot: bool,
    /// Freinée par sa limite de watts.
    pub capped: bool,
    pub watts: Option<f32>,
    /// Limite de watts en vigueur : elle change avec le mode du portable.
    pub limit: Option<f32>,
}

pub struct Nvml {
    card: Device,
    reasons: Ask64,
    watts: Ask32,
    limit: Ask32,
    close: Plain,
}

impl Nvml {
    pub fn open() -> Option<Nvml> {
        const DLL: &str = "nvml.dll";
        if !win::load_system(DLL) {
            return None; // pas de carte NVIDIA
        }
        let f = |n: &CStr| win::proc_address(DLL, n);
        unsafe {
            let init: Plain = std::mem::transmute(f(c"nvmlInit_v2")?);
            let pick: Pick = std::mem::transmute(f(c"nvmlDeviceGetHandleByIndex_v2")?);
            let mut n = Nvml {
                card: std::ptr::null_mut(),
                // Renommée par NVIDIA ; l'ancien nom reste sur les vieux pilotes.
                reasons: std::mem::transmute(f(c"nvmlDeviceGetCurrentClocksEventReasons").or_else(|| f(c"nvmlDeviceGetCurrentClocksThrottleReasons"))?),
                watts: std::mem::transmute(f(c"nvmlDeviceGetPowerUsage")?),
                limit: std::mem::transmute(f(c"nvmlDeviceGetEnforcedPowerLimit")?),
                close: std::mem::transmute(f(c"nvmlShutdown")?),
            };
            if init() != 0 {
                std::mem::forget(n);
                return None;
            }
            (pick(0, &mut n.card) == 0).then_some(n)
        }
    }

    pub fn read(&self) -> Reading {
        // Certains portables renvoient un nombre absurde au lieu d'une erreur.
        let power = |ask: Ask32| {
            let mut v = 0u32;
            let w = if unsafe { ask(self.card, &mut v) } == 0 { v as f32 / 1000.0 } else { 0.0 };
            (3.0..800.0).contains(&w).then_some(w)
        };
        let mut r = 0u64;
        let known = unsafe { (self.reasons)(self.card, &mut r) } == 0;
        Reading { hot: known && r & HEAT != 0, capped: known && r & POWER != 0, watts: power(self.watts), limit: power(self.limit) }
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        unsafe { (self.close)() };
    }
}
