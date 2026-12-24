//! Verre dépoli des fenêtres posées sur la page : on devine ce qu'il y a dessous, flou et
//! assombri. Windows ne sait flouter que ce qui est derrière toute l'appli ; ici, c'est
//! notre propre dessin qu'on reprend, réduit et lissé par la carte graphique. Rien n'est
//! calculé tant qu'aucune fenêtre n'est ouverte.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{Painter, PaintCallback, PaintCallbackInfo, Rect};
use eframe::egui_glow::{CallbackFn, ShaderVersion};
use eframe::glow::{self, HasContext as _, PixelUnpackData};

/// 0 : jamais essayé ; 1 : marche ; 2 : cette carte graphique refuse.
static ETAT: AtomicU8 = AtomicU8::new(0);
static OUTILS: Mutex<Option<Outils>> = Mutex::new(None);

/// Débord lu autour de la fenêtre, en points : sans lui, le flou s'arrêterait net au bord.
const DEBORD: f32 = 56.0;
/// Le flou est calculé au huitième de la taille.
const PART: i32 = 8;

struct Outils {
    vide: glow::VertexArray,
    lisse: glow::Program,
    pose: glow::Program,
    /// Moitié, quart, huitième, puis un deuxième huitième pour aller et venir.
    toiles: [(glow::Framebuffer, glow::Texture); 4],
    taille: [i32; 2],
    format: i32,
}

pub fn possible() -> bool {
    ETAT.load(Ordering::Relaxed) != 2
}

/// Remplace ce qui est dessiné dans `r` par son flou. `force` : 0, rien ; 1, tout.
pub fn vitre(p: &Painter, r: Rect, rayon: f32, force: f32) {
    let f = move |i: PaintCallbackInfo, g: &eframe::egui_glow::Painter| {
        let mut o = OUTILS.lock().unwrap_or_else(|e| e.into_inner());
        let gl: &Arc<glow::Context> = g.gl();
        unsafe {
            if o.is_none() && ETAT.load(Ordering::Relaxed) == 0 {
                *o = Outils::new(gl);
                ETAT.store(if o.is_some() { 1 } else { 2 }, Ordering::Relaxed);
                if o.is_none() {
                    crate::config::log("verre dépoli des fenêtres : refusé par la carte graphique, fond plein à la place");
                }
            }
            if let Some(o) = o.as_mut() {
                o.dessiner(gl, &i, rayon * i.pixels_per_point, force);
            }
        }
    };
    p.add(PaintCallback { rect: r, callback: Arc::new(CallbackFn::new(f)) });
}

const SOMMETS: &str = "out vec2 uv;
void main() {
    uv = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1));
    gl_Position = vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}";

const LISSE: &str = "in vec2 uv; out vec4 c; uniform sampler2D t; uniform vec2 pas;
void main() {
    vec4 s = vec4(0.0); float n = 0.0;
    for (int i = -10; i <= 10; i++) {
        float x = float(i); float k = exp(-x * x / 26.0);
        s += k * texture(t, uv + x * pas); n += k;
    }
    c = s / n;
}";

/// `passe` 0 efface la place selon la forme, 1 y ajoute le flou. Un grain d'un demi-niveau
/// évite les marches dans les dégradés sombres.
const POSE: &str = "in vec2 uv; out vec4 c; uniform sampler2D t; uniform vec4 zone; uniform vec2 taille; uniform float rayon, force; uniform int passe;
void main() {
    vec2 p = uv * taille;
    vec2 q = abs(p - taille * 0.5) - (taille * 0.5 - rayon);
    float k = clamp(0.5 - (length(max(q, 0.0)) - rayon), 0.0, 1.0) * force;
    if (passe == 0) { c = vec4(0.0, 0.0, 0.0, k); return; }
    vec4 f = texture(t, zone.xy + uv * zone.zw);
    float y = dot(f.rgb, vec3(0.30, 0.59, 0.11));
    f.rgb = max(mix(vec3(y), f.rgb, 1.5), 0.0);
    float g = fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453) - 0.5;
    c = vec4((f.rgb + g / 255.0) * k, f.a * k);
}";

impl Outils {
    unsafe fn new(gl: &glow::Context) -> Option<Outils> {
        let v = ShaderVersion::get(gl);
        if !v.is_new_shader_interface() {
            return None;
        }
        let tete = format!("{}{}", v.version_declaration(), if v.is_embedded() { "precision highp float;\nprecision highp int;\n" } else { "" });
        let programme = |fond: &str| -> Option<glow::Program> {
            let p = gl.create_program().ok()?;
            for (genre, code) in [(glow::VERTEX_SHADER, SOMMETS), (glow::FRAGMENT_SHADER, fond)] {
                let s = gl.create_shader(genre).ok()?;
                gl.shader_source(s, &format!("{tete}{code}"));
                gl.compile_shader(s);
                if !gl.get_shader_compile_status(s) {
                    crate::config::log(&format!("verre dépoli : {}", gl.get_shader_info_log(s)));
                    return None;
                }
                gl.attach_shader(p, s);
                gl.delete_shader(s);
            }
            gl.link_program(p);
            gl.get_program_link_status(p).then_some(p)
        };
        let (lisse, pose) = (programme(LISSE)?, programme(POSE)?);
        let vide = gl.create_vertex_array().ok()?;
        let mut toiles = vec![];
        for _ in 0..4 {
            toiles.push((gl.create_framebuffer().ok()?, gl.create_texture().ok()?));
        }
        // Une précision plus fine que l'écran : le flou d'une zone sombre reste lisse.
        let format = if v.is_embedded() { glow::RGBA8 } else { glow::RGBA16F } as i32;
        let mut o = Outils { vide, lisse, pose, toiles: toiles.try_into().ok()?, taille: [0; 2], format };
        let bon = o.ajuster(gl, [256, 256]);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        bon.then_some(o)
    }

    /// Taille de chaque toile, pour une zone de tant de pixels.
    fn cote(i: usize, taille: [i32; 2]) -> [i32; 2] {
        let k = [2, 4, PART, PART][i];
        taille.map(|v| (v / k).max(1))
    }

    unsafe fn ajuster(&mut self, gl: &glow::Context, taille: [i32; 2]) -> bool {
        if taille == self.taille {
            return true;
        }
        self.taille = taille;
        self.toiles.iter().enumerate().all(|(i, (f, t))| {
            let [w, h] = Self::cote(i, taille);
            gl.bind_texture(glow::TEXTURE_2D, Some(*t));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, self.format, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, PixelUnpackData::Slice(None));
            for (quoi, v) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, quoi, v as i32);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(*f));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(*t), 0);
            gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE
        })
    }

    unsafe fn dessiner(&mut self, gl: &glow::Context, i: &PaintCallbackInfo, rayon: f32, force: f32) {
        let v = i.viewport_in_pixels();
        let [sw, sh] = i.screen_size_px.map(|x| x as i32);
        let m = (DEBORD * i.pixels_per_point) as i32;
        // La zone lue, depuis le bas à gauche de la fenêtre. Un multiple du huitième, pour
        // que chaque réduction tombe juste.
        let (x0, y0) = ((v.left_px - m).max(0), (v.from_bottom_px - m).max(0));
        let (x1, y1) = ((v.left_px + v.width_px + m).min(sw), (v.from_bottom_px + v.height_px + m).min(sh));
        let taille = [(x1 - x0) / PART * PART, (y1 - y0) / PART * PART];
        if taille[0] < PART || taille[1] < PART || !self.ajuster(gl, taille) {
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            return;
        }
        gl.disable(glow::SCISSOR_TEST);
        let mut de = (None, [x0, y0, x0 + taille[0], y0 + taille[1]]);
        for n in 0..3 {
            let [w, h] = Self::cote(n, taille);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, de.0);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.toiles[n].0));
            let s = de.1;
            gl.blit_framebuffer(s[0], s[1], s[2], s[3], 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::LINEAR);
            de = (Some(self.toiles[n].0), [0, 0, w, h]);
        }
        let lieu = |p: glow::Program, n: &str| gl.get_uniform_location(p, n);
        gl.bind_vertex_array(Some(self.vide));
        gl.active_texture(glow::TEXTURE0);
        gl.disable(glow::BLEND);
        gl.use_program(Some(self.lisse));
        gl.uniform_1_i32(lieu(self.lisse, "t").as_ref(), 0);
        let [w, h] = Self::cote(2, taille);
        gl.viewport(0, 0, w, h);
        for (vers, source, pas) in [(3, 2, [1.0 / w as f32, 0.0]), (2, 3, [0.0, 1.0 / h as f32])] {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.toiles[vers].0));
            gl.bind_texture(glow::TEXTURE_2D, Some(self.toiles[source].1));
            gl.uniform_2_f32(lieu(self.lisse, "pas").as_ref(), pas[0], pas[1]);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        }
        // Retour à la fenêtre : la place est effacée selon sa forme, puis le flou s'y pose.
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.viewport(v.left_px, v.from_bottom_px, v.width_px, v.height_px);
        gl.enable(glow::SCISSOR_TEST);
        gl.enable(glow::BLEND);
        gl.use_program(Some(self.pose));
        gl.bind_texture(glow::TEXTURE_2D, Some(self.toiles[2].1));
        let u = |n: &str| lieu(self.pose, n);
        let t = taille.map(|v| v as f32);
        gl.uniform_1_i32(u("t").as_ref(), 0);
        gl.uniform_4_f32(u("zone").as_ref(), (v.left_px - x0) as f32 / t[0], (v.from_bottom_px - y0) as f32 / t[1], v.width_px as f32 / t[0], v.height_px as f32 / t[1]);
        gl.uniform_2_f32(u("taille").as_ref(), v.width_px as f32, v.height_px as f32);
        gl.uniform_1_f32(u("rayon").as_ref(), rayon);
        gl.uniform_1_f32(u("force").as_ref(), force);
        for (n, a, b) in [(0, glow::ZERO, glow::ONE_MINUS_SRC_ALPHA), (1, glow::ONE, glow::ONE)] {
            gl.uniform_1_i32(u("passe").as_ref(), n);
            gl.blend_func(a, b);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        }
        gl.bind_vertex_array(None);
        gl.use_program(None);
    }
}
