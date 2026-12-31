//! Essai complet sous console : applique, vérifie, rétablit, compare.
use pleinregime::{apps, art, config::Config, drivers, engine::*, fps, games, health, history, images, laptop, limits, metrics, ram, store, tidy, trace, upscale, win};
use std::time::{Duration, Instant};

fn reg(path: &str, name: &str) -> String {
    use winreg::{enums::*, RegKey};
    match RegKey::predef(HKEY_CURRENT_USER).open_subkey(path).and_then(|k| k.get_raw_value(name)) {
        Ok(v) => format!("{:?}", v),
        Err(_) => "absent".into(),
    }
}

fn photo() -> Vec<String> {
    let mut v = vec![format!("plan {:?}", win::active_power_plan()), format!("anim {}", win::animations_enabled())];
    for (p, n) in [
        ("Software\\Microsoft\\GameBar", "AutoGameModeEnabled"),
        ("Software\\Microsoft\\GameBar", "AllowAutoGameMode"),
        ("System\\GameConfigStore", "GameDVR_Enabled"),
        ("Software\\Microsoft\\Windows\\CurrentVersion\\GameDVR", "AppCaptureEnabled"),
        ("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "EnableTransparency"),
        ("Software\\Microsoft\\DirectX\\UserGpuPreferences", "C:\\jeux\\test\\jeu.exe"),
        ("Software\\Microsoft\\Windows\\CurrentVersion\\PushNotifications", "ToastEnabled"),
    ] {
        v.push(format!("{n} = {}", reg(p, n)));
    }
    v
}

fn attendre(e: &Engine, p: Phase, s: u64) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(s) {
        if e.phase() == p {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Un appareil imaginaire, pour y poser un pilote d'essai.
fn creer(id: &str) -> bool {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    let w = |s: &str| s.encode_utf16().chain([0, 0]).collect::<Vec<u16>>();
    let system = windows_sys::core::GUID::from_u128(0x4d36e97d_e325_11ce_bfc1_08002be10318);
    unsafe {
        let set = SetupDiCreateDeviceInfoList(&system, null_mut());
        let mut d: SP_DEVINFO_DATA = std::mem::zeroed();
        d.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        let ids = w(id);
        SetupDiCreateDeviceInfoW(set, w("PLEINREGIME").as_ptr(), &system, null(), null_mut(), DICD_GENERATE_ID, &mut d) != 0
            && SetupDiSetDeviceRegistryPropertyW(set, &mut d, SPDRP_HARDWAREID, ids.as_ptr() as *const u8, ids.len() as u32 * 2) != 0
            && SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set, &d) != 0
    }
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    if arg == "detecter" {
        for g in games::detect() {
            println!("{:<34} trouvé={} protégé={} cible={} {} proc={:?} exe={:?} image={} logo={}", g.name, g.found(), g.protected, g.target, g.args, g.processes, g.main_exes, g.hero, g.icon);
        }
        println!("mode {:?} / {} modes / diag {:?}", win::current_mode(), win::all_modes().len(), diagnose());
        println!("mémoire {:?}", win::memory());
        return;
    }
    if arg == "etat" {
        println!("appels par nom {} calculs {} ménage {}", health::call_check(), health::self_check(), health::sweep_check());
        health::trial().iter().for_each(|l| println!("{l}"));
        println!("{}", store::trial());
        return;
    }
    // Un pilote d'essai, sans programme : version 1, version 2, puis retour à la 1.
    if arg == "pilote" {
        let id = "root\\pleinregime_essai";
        let dir = std::env::args().nth(2).unwrap_or_default();
        let put = |v: &str| {
            let r = std::process::Command::new("pnputil").args(["/add-driver", &format!("{dir}\\{v}\\essai.inf"), "/install"]).output();
            println!("pose {v} : {:?}", r.map(|r| (r.status.code(), String::from_utf8_lossy(&r.stdout).replace("\r\n", " | "))));
            std::thread::sleep(Duration::from_secs(3));
            println!("  en place : {:?}", drivers::trial(id));
        };
        println!("appareil créé : {}", creer(id));
        put("v1");
        let old = drivers::trial(id).map(|t| t.2).unwrap_or_default();
        let before = drivers::Pulse::take();
        put("v2");
        println!("rien de perdu : {:?}", before.check());
        println!("retour (Windows, réserve) : {:?}", drivers::trial_back(id, "refuse"));
        println!("  en place : {:?}", drivers::trial(id));
        put("v2");
        println!("retour par la réserve, {old} : {}", drivers::trial_again(&old));
        println!("  en place : {:?}", drivers::trial(id));
        return;
    }
    if arg == "appli" {
        // Une seule appli, la première proposée.
        match store::upgrades().unwrap_or_default().first() {
            Some(u) => println!("{u:?} : {:?}", store::upgrade(u)),
            None => println!("aucune appli à mettre à jour"),
        }
        return;
    }
    if arg == "installe" {
        println!("{}", health::trial_install());
        return;
    }
    if arg == "calculs" {
        println!("images: {:?}", fps::self_check());
        println!("moteurs: {} dates: {} présence: {} cadrage: {}", metrics::self_check(), history::self_check(), self_check(), images::self_check());
        println!(
            "frein: {} portable: {} allégé: {} images en plus: {} barrettes: {} illustrations: {} échange: {}",
            limits::self_check(), laptop::self_check(), tidy::self_check(), upscale::self_check(), ram::self_check(),
            art::self_check(), win::page_file_check()
        );
        println!("écran gardé: {} trous des courbes: {}", pleinregime::remember::self_check(), pleinregime::charts::hole_check());
        println!("saccades: {} lanceur: {} déroulé: {} mise à jour: {} rangement: {} anticheat: {} noms: {} famille: {}", fps::hitch_check(), fps::launcher_check(), trace::self_check(), pleinregime::update::self_check(), pleinregime::update::rangement_check(), games::guard_check(), games::names_check(), win::family_check());
        println!("pc: {:?} portable {} geste {:?} pages lues {:?}", laptop::model(), win::is_laptop(), laptop::tip(), win::pages_read());
        println!("carte: {:?} écrans: {}", metrics::card(), win::screen_count());
        println!("état du pc: {} appels par nom: {} ménage: {}", health::self_check(), health::call_check(), health::sweep_check());
        println!("images par seconde: {:?}", fps::Fps::start(vec![1]).map(|f| f.score()));
        let mut p = metrics::Probe::new(&metrics::card());
        std::thread::sleep(Duration::from_secs(1));
        let s = p.sample(&["jeu.exe".into()], &apps::catalog(&[]));
        println!("mem {:?} cpu {:?} gpu {:?} temp {:?}", s.parts_mem, s.parts_cpu, s.parts_gpu, s.heat);
        println!("disque {:?}", s.disk);
        println!("jeu en demande {} plus lourds {:?} barrettes {}", s.wanted, s.heaviest, ram::describe());
        println!("programmes {} fenêtres {:?}", win::usage().len(), win::windowed_programs());
        println!("écran principal seul: {} retour: {}", win::main_screen_only(), win::restore_screens());
        return;
    }
    if arg == "duo" {
        // Overlay et plein écran sans bordure ensemble, comme pendant une partie.
        use pleinregime::overlay::{Measure, Overlay, Reading, Shown};
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let pids: Vec<u32> = win::processes().iter().filter(|p| p.name.eq_ignore_ascii_case("javaw.exe")).map(|p| p.pid).collect();
        let quoi = std::env::args().nth(2).unwrap_or_default();
        let o = Overlay::start();
        o.set(Reading { shown: vec![Shown { what: Measure::Memory, value: 80, alert: false }], percent: 100, opacity: 80, ..Default::default() }, &pids);
        let f = quoi.contains('f').then(pleinregime::frame::Frame::start);
        for i in 0..8 {
            if let Some(f) = &f {
                f.set(&pids);
            }
            std::thread::sleep(Duration::from_millis(700));
            unsafe {
                let c: Vec<u16> = "PleinRegimeOverlay\0".encode_utf16().collect();
                let w = FindWindowW(c.as_ptr(), std::ptr::null());
                let mut r = std::mem::zeroed();
                GetWindowRect(w, &mut r);
                let mut pid = 0;
                GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
                println!("{i} overlay {w:?} visible {} place {} {} {} {} devant {}", IsWindowVisible(w), r.left, r.top, r.right, r.bottom, pids.contains(&pid));
            }
        }
        return;
    }
    if arg == "cadre" {
        // Plein écran sans bordure, pendant tant de secondes, pour un javaw.exe déjà ouvert.
        let f = pleinregime::frame::Frame::start();
        f.set(&win::processes().iter().filter(|p| p.name.eq_ignore_ascii_case("javaw.exe")).map(|p| p.pid).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_secs(std::env::args().nth(2).and_then(|n| n.parse().ok()).unwrap_or(10)));
        drop(f);
        std::thread::sleep(Duration::from_millis(600));
        return;
    }
    if arg == "compteur" {
        // L'overlay avec toutes ses mesures : bleu, vert, rouge, opacité dans compteur.bin.
        use pleinregime::overlay::{picture, Measure, Reading, Shown};
        let v: Vec<u32> = std::env::args().skip(2).filter_map(|a| a.parse().ok()).collect();
        let shown = Measure::ALL.into_iter().zip(v).map(|(what, value)| Shown { what, value, alert: what == Measure::Heat && value > 84 }).collect();
        let opacity = std::env::args().find_map(|a| a.strip_prefix("fond=").and_then(|v| v.parse().ok())).unwrap_or(80);
        let (px, w, h) = picture(&Reading { shown, opacity, stacked: std::env::args().any(|a| a == "colonne"), ..Default::default() }, 3.0, std::env::args().any(|a| a == "libre")).unwrap();
        std::fs::write("compteur.bin", px).unwrap();
        println!("{w}x{h}");
        return;
    }
    if arg == "ajout" {
        // Ce que l'appli retient d'un programme ajouté à la main.
        for p in std::env::args().skip(2) {
            let g = games::from_exe(std::path::Path::new(&p));
            println!("{:?} numéro {:?}", games::names(&g), games::steam_number(&g));
            println!("{}", serde_json::to_string(&g).unwrap());
        }
        return;
    }
    if arg == "discret" {
        // Rouvrir une appli comme après une partie : réduite, sans passer devant.
        let cible = std::env::args().nth(2).unwrap_or_default();
        println!("lancé {}", win::launch_quietly(&cible, &std::env::args().nth(3).unwrap_or_default()));
        println!("au démarrage : {:?}", tidy::quiet_start("essaidemarrage.exe"));
        return;
    }
    if arg == "techniques" {
        for g in games::detect() {
            let f = upscale::look(&g);
            println!("{} : {f:?}", g.name);
            upscale::advice(&g, "NVIDIA GeForce RTX 3060 Laptop GPU", &f, None).iter().for_each(|(a, b)| println!("    {a} : {b}"));
        }
        return;
    }
    if arg == "leger" {
        let dire = |s: &tidy::State| {
            for (f, e) in tidy::FEATURES.iter().zip(&s.features) {
                println!("  {} actif={} mémoire={}", f.title, e.0, e.1);
            }
            for a in &s.startup {
                println!("  démarrage : {} actif={} reste={:?}", a.label, a.on, a.stays);
            }
            println!("  gardées {} changements {}", s.kept, s.changed);
        };
        println!("AVANT");
        dire(&tidy::read());
        println!("ALLÉGÉ {:?}", tidy::lighten());
        dire(&tidy::read());
        if std::env::args().nth(2).is_some() {
            return;
        }
        println!("REMIS, refusés {}", tidy::restore_all());
        dire(&tidy::read());
        return;
    }
    if arg == "raccourci" {
        let l = win::desktop_link();
        println!("bureau : {l:?}");
        if let (Some(l), Ok(me)) = (l, std::env::current_exe()) {
            println!("créé {:?} ; existe {} ; cible {:?}", win::make_link(&l, &me), l.is_file(), win::link_target(&l));
            println!("tenu à jour {} ; plus récente {:?}", win::refresh_link(), win::newer_version());
        }
        return;
    }
    if arg == "illustrer" {
        for g in games::detect() {
            println!("{} : gardée {:?} nouvelle {}", g.name, art::kept(&g), art::fetch(&g));
        }
        return;
    }
    if arg == "memoire" {
        let pid = std::process::id();
        println!("ancienne {:?} puis {:?}", win::set_memory_priority(pid, 2), win::set_memory_priority(pid, 5));
        println!("fichier d'échange fixe : {:?}", win::fixed_page_file());
        return;
    }
    if arg == "nvml" {
        println!("{:?}", pleinregime::nvml::Nvml::open().map(|n| n.read()));
        return;
    }
    if arg == "remettre" {
        println!("refusés {}", tidy::restore_all());
        return;
    }
    if arg == "demarrage" {
        println!("activé : {}", win::set_autostart(true));
        std::thread::sleep(Duration::from_secs(4));
        println!("retiré : {}", win::set_autostart(false));
        return;
    }
    if arg == "service" {
        let n = "Spooler";
        println!("tourne={} arrêt={}", win::service_running(n), win::stop_service(n));
        std::thread::sleep(Duration::from_secs(2));
        println!("tourne={} reprise={}", win::service_running(n), win::start_service(n));
        std::thread::sleep(Duration::from_secs(2));
        println!("tourne={}", win::service_running(n));
        let g = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
        println!("guid aller-retour : {}", win::guid_from_str(g).map(|x| win::guid_to_string(&x)).as_deref() == Some(g));
        return;
    }
    if arg == "reparer" {
        println!("recover: {:?}", recover());
        println!("{}", photo().join("\n"));
        return;
    }
    let mut g = games::from_exe(std::path::Path::new("C:\\jeux\\test\\jeu.exe"));
    println!("jeu: {g:?}");
    g.protected = arg == "protege";
    let avant = photo();
    println!("AVANT\n{}\napplis {:?}", avant.join("\n"), apps::running(&apps::catalog(&[]), &win::usage()).iter().map(|r| (r.label.clone(), r.memory)).collect::<Vec<_>>());
    let e = Engine::default();
    e.update(&Config::default(), &[]);
    e.observe(|| {});
    e.start(g, if arg == "temoin" { Run::Quiet } else { Run::Boost });
    println!("en jeu: {}", attendre(&e, Phase::Playing, 60));
    std::thread::sleep(Duration::from_secs(1));
    println!("PENDANT\n{}", photo().join("\n"));
    for l in &e.status.lock().unwrap().lines {
        println!("  {:?} {}", l.outcome, l.text);
    }
    println!("applis {:?}", apps::running(&apps::catalog(&[]), &win::usage()).iter().map(|r| r.label.clone()).collect::<Vec<_>>());
    if arg == "crash" {
        println!("arrêt brutal simulé");
        std::process::abort();
    }
    println!("fin: {}", attendre(&e, Phase::Idle, 60));
    println!("bilan: {:#?}", e.status.lock().unwrap().ending);
    let apres = photo();
    println!("APRÈS identique à AVANT : {}", avant == apres);
    if avant != apres {
        println!("{}", apres.join("\n"));
    }
    std::thread::sleep(Duration::from_secs(2));
    println!("applis {:?}", apps::running(&apps::catalog(&[]), &win::usage()).iter().map(|r| r.label.clone()).collect::<Vec<_>>());
}
