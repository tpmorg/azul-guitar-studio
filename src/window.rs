//! The window, drawn to look like a stereo receiver from around 1980: brushed
//! metal, wood ends, machined knobs and a glowing display behind black glass.
//! Everything is painted from shapes here; there are no image files.
//!
//! Drag a knob up or down to turn it, hold Shift for fine steps, and
//! double-click to put it back to its starting value. Every knob shows its value,
//! and the display repeats the one under the pointer in large type. An effect
//! that is off is dimmed, but its knobs still turn.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;
use std::time::Instant;

use crate::{P, AzulParams, looper};
use azul_dsp::{MAX_LAYERS, Mode};
use egui::{
    Align2, Color32, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Id, Mesh, Painter,
    Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use truce_core::editor::{PluginContext, PluginContextReadF32};
use truce_params::Params;

type Ctx = PluginContext<AzulParams>;

pub const SIZE: (u32, u32) = (1230, 732);
pub const TEXT_FONT: &[u8] = include_bytes!("../assets/fonts/Barlow-Medium.ttf");
const WIDE_FONT: &[u8] = include_bytes!("../assets/fonts/Michroma-Regular.ttf");

const WOOD_W: f32 = 22.0;
const INK: Color32 = Color32::from_rgb(28, 36, 48);
const INK_SOFT: Color32 = Color32::from_rgb(78, 90, 106);
const GLOW: Color32 = Color32::from_rgb(120, 236, 226);
const GLOW_DIM: Color32 = Color32::from_rgb(22, 50, 52);
const HOT: Color32 = Color32::from_rgb(255, 112, 78);
const HOT_DIM: Color32 = Color32::from_rgb(58, 28, 24);
const GLASS: Color32 = Color32::from_rgb(9, 11, 13);
const LAMP: Color32 = Color32::from_rgb(255, 92, 60);
const AMBER: Color32 = Color32::from_rgb(255, 190, 70);

/// Steel with a cool blue cast. 0 is black and 1 is nearly white.
fn steel(v: f32) -> Color32 {
    let part = |tint: f32| ((v * tint).clamp(0.0, 1.0) * 255.0) as u8;
    Color32::from_rgb(part(0.94), part(0.98), part(1.03))
}

fn text(p: &Painter, at: Pos2, align: Align2, words: &str, size: f32, color: Color32) {
    p.text(at, align, words, FontId::proportional(size), color);
}

/// The wide lettering. It loads on the first frame and is ready on the next.
fn wide(ctx: &egui::Context, size: f32) -> FontId {
    let family = FontFamily::Name("wide".into());
    let ready = ctx.fonts(|f| f.families().contains(&family));
    if !ready {
        let asked = Id::unique("wide font asked for");
        if !ctx.data(|d| d.get_temp::<bool>(asked).unwrap_or(false)) {
            let mut fonts = FontDefinitions::empty();
            for (name, bytes) in [("text", TEXT_FONT), ("wide", WIDE_FONT)] {
                fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
            }
            fonts.families.insert(FontFamily::Proportional, vec!["text".into()]);
            fonts.families.insert(FontFamily::Monospace, vec!["text".into()]);
            fonts.families.insert(family, vec!["wide".into(), "text".into()]);
            ctx.set_fonts(fonts);
            ctx.data_mut(|d| d.insert_temp(asked, true));
        }
        ctx.request_repaint();
        return FontId::proportional(size);
    }
    FontId::new(size, family)
}

/// A rectangle that fades from one colour at the top to another at the bottom.
fn fade(p: &Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    for (at, c) in [(r.left_top(), top), (r.right_top(), top), (r.right_bottom(), bottom), (r.left_bottom(), bottom)] {
        m.colored_vertex(at, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}

/// Repeatable noise from 0 to 1, so the grain is the same on every frame.
fn grain(n: u32) -> f32 {
    let x = n.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    let x = (x ^ (x >> 15)).wrapping_mul(0x85EB_CA6B);
    ((x ^ (x >> 13)) & 0xffff) as f32 / 65535.0
}

fn case(p: &Painter, all: Rect) {
    fade(p, all, steel(0.83), steel(0.70));
    for n in 0..(all.height() * 2.0) as u32 {
        let y = all.top() + n as f32 * 0.5;
        let g = grain(n);
        let c = if g > 0.5 { Color32::from_white_alpha(((g - 0.5) * 52.0) as u8) } else { Color32::from_black_alpha(((0.5 - g) * 34.0) as u8) };
        p.hline(all.x_range(), y, Stroke::new(0.5, c));
    }
    for (left, seed) in [(all.left(), 0), (all.right() - WOOD_W, 900)] {
        let r = Rect::from_min_size(pos2(left, all.top()), vec2(WOOD_W, all.height()));
        fade(p, r, Color32::from_rgb(112, 66, 36), Color32::from_rgb(78, 43, 23));
        for n in 0..22u32 {
            let x = r.left() + (n as f32 + grain(n + seed)) * WOOD_W / 22.0;
            let sway = 1.6 * (grain(n + seed + 50) - 0.5);
            let points = (0..=12).map(|k| {
                let t = k as f32 / 12.0;
                pos2((x + sway * (t * 7.0 + n as f32 * 0.4).sin()).clamp(r.left(), r.right()), r.top() + t * r.height())
            });
            let c = Color32::from_rgba_unmultiplied(40, 18, 8, (30.0 + 70.0 * grain(n + seed + 99)) as u8);
            p.add(Shape::line(points.collect(), Stroke::new(0.9, c)));
        }
        let seam = if seed == 0 { r.right() } else { r.left() };
        p.vline(seam, all.y_range(), Stroke::new(1.5, Color32::from_black_alpha(140)));
    }
}

/// A groove cut into the metal.
fn groove(p: &Painter, from: Pos2, to: Pos2) {
    p.line_segment([from, to], Stroke::new(1.0, Color32::from_black_alpha(90)));
    let d = if from.x == to.x { vec2(1.0, 0.0) } else { vec2(0.0, 1.0) };
    p.line_segment([from + d, to + d], Stroke::new(1.0, Color32::from_white_alpha(130)));
}

fn point(center: Pos2, angle: f32, radius: f32) -> Pos2 {
    center + Vec2::angled(angle) * radius
}

/// A turned metal disc: bright where it catches the light, darker between.
fn disc(p: &Painter, c: Pos2, r: f32, light: f32, contrast: f32) {
    let mut m = Mesh::default();
    m.colored_vertex(c, steel(light));
    let steps = 96;
    for n in 0..=steps {
        let a = n as f32 / steps as f32 * TAU;
        let shine = (2.0 * (a + PI * 0.27)).cos().powi(3);
        m.colored_vertex(point(c, a, r), steel(light + contrast * shine));
    }
    for n in 1..=steps {
        m.add_triangle(0, n, n + 1);
    }
    p.add(Shape::mesh(m));
}

const FROM: f32 = PI * 0.75;
const SWEEP: f32 = PI * 1.5;

fn info(ctx: &Ctx, id: P) -> Option<(f64, f64)> {
    let id = u32::from(id);
    let infos = ctx.params().param_infos();
    let i = infos.iter().find(|i| i.id == id)?;
    Some((i.default_plain, i.range.normalize(i.default_plain)))
}

/// Remembers what to show on the display. `None` shows the resting text.
#[derive(Default)]
struct Touched(Option<(String, String)>);

#[allow(clippy::too_many_arguments)]
fn knob(ui: &mut Ui, ctx: &Ctx, touched: &mut Touched, c: Pos2, r: f32, id: P, label: &str, full_name: &str, lit: bool) {
    let area = Rect::from_center_size(c, Vec2::splat(r * 2.0 + 14.0));
    let hit = ui.interact(area, ui.scope_id().with(("knob", u32::from(id))), Sense::click_and_drag());
    let mut value = ctx.get_param(id);
    if hit.drag_started() {
        ctx.begin_edit(id);
    }
    if hit.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.15 } else { 1.0 };
        let next = (value - hit.drag_delta().y / 170.0 * fine).clamp(0.0, 1.0);
        if next != value {
            value = next;
            ctx.set_param(id, f64::from(value));
        }
    }
    if hit.drag_stopped() {
        ctx.end_edit(id);
    }
    if hit.double_clicked()
        && let Some((_, start)) = info(ctx, id)
    {
        ctx.begin_edit(id);
        ctx.set_param(id, start);
        ctx.end_edit(id);
        value = start as f32;
    }
    let busy = hit.hovered() || hit.dragged();
    if busy {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        touched.0 = Some((full_name.to_uppercase(), ctx.format_param(u32::from(id))));
    }

    let p = ui.painter();
    let ticks = if r > 35.0 { 20 } else { 10 };
    for n in 0..=ticks {
        let a = FROM + SWEEP * n as f32 / ticks as f32;
        let long = n % (ticks / 2) == 0;
        let len = if long { 6.0 } else { 3.5 };
        p.line_segment([point(c, a, r + 3.5), point(c, a, r + 3.5 + len)], Stroke::new(if long { 1.4 } else { 1.0 }, INK));
    }
    for n in 0..5 {
        let spread = 1.0 + n as f32 * 1.1;
        p.circle_filled(c + vec2(1.2, 3.2), r + spread - 1.0, Color32::from_black_alpha(20));
    }
    // Knurled edge, bevel and face.
    p.circle_filled(c, r, steel(0.30));
    let ridges = (r * 2.6) as usize;
    for n in 0..ridges {
        let a = n as f32 / ridges as f32 * TAU;
        let lit = 0.48 + 0.34 * (a + PI * 0.75).cos().max(-0.7);
        p.line_segment([point(c, a, r - 3.5), point(c, a, r - 0.3)], Stroke::new(1.0, steel(lit)));
    }
    p.circle_filled(c, r - 3.2, steel(0.46));
    disc(p, c, r - 4.0, 0.80, 0.17);
    for n in 1..=(r / 6.0) as usize {
        p.circle_stroke(c, n as f32 * 5.0, Stroke::new(0.5, Color32::from_black_alpha(16)));
    }
    if busy {
        p.circle_stroke(c, r + 0.5, Stroke::new(1.5, LAMP));
    }
    if !lit {
        p.circle_filled(c, r, Color32::from_rgba_unmultiplied(169, 176, 186, 120));
    }
    let a = FROM + SWEEP * value;
    p.line_segment([point(c, a, r * 0.42), point(c, a, r - 4.5)], Stroke::new(if r > 35.0 { 3.2 } else { 2.6 }, INK));
    let (ink, soft) = if lit { (INK, steel(0.22)) } else { (steel(0.42), steel(0.42)) };
    text(p, c + vec2(0.0, r + 10.0), Align2::CENTER_TOP, label, 12.0, ink);
    text(p, c + vec2(0.0, r + 24.0), Align2::CENTER_TOP, &ctx.format_param(u32::from(id)), 12.5, soft);
}

fn lamp(p: &Painter, c: Pos2, on: bool) {
    lamp_in(p, c, on, LAMP);
}

fn lamp_in(p: &Painter, c: Pos2, on: bool, color: Color32) {
    if on {
        for (r, a) in [(8.0, 22), (5.5, 46)] {
            p.circle_filled(c, r, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a));
        }
    }
    p.circle_filled(c, 3.2, if on { color } else { Color32::from_rgb(82, 34, 28) });
    p.circle_stroke(c, 3.6, Stroke::new(0.8, Color32::from_black_alpha(150)));
}

/// A push button that looks pressed in when it's on. True when clicked.
fn button(ui: &mut Ui, r: Rect, name: &str, on: bool) -> bool {
    push(ui, r, name, on).clicked()
}

fn push(ui: &mut Ui, r: Rect, name: &str, on: bool) -> Response {
    let hit = ui.interact(r.expand(3.0), ui.scope_id().with(("button", name)), Sense::click());
    if hit.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let p = ui.painter();
    p.rect_filled(r.expand(1.8), 3.0, steel(0.22));
    if on {
        fade(p, r, steel(0.58), steel(0.74));
        p.hline(r.x_range(), r.top() + 0.5, Stroke::new(1.5, Color32::from_black_alpha(90)));
    } else {
        fade(p, r, steel(0.95), steel(0.70));
        p.hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, Color32::WHITE));
    }
    if hit.hovered() {
        p.rect_stroke(r.expand(1.8), 3.0, Stroke::new(1.0, LAMP), StrokeKind::Outside);
    }
    hit
}

fn set(ctx: &Ctx, id: P, value: f64) {
    ctx.begin_edit(id);
    ctx.set_param(id, value);
    ctx.end_edit(id);
}

struct Knob(P, &'static str);

/// The name, lamp and switch of an effect. Returns whether it is on.
fn switch(ui: &mut Ui, ctx: &Ctx, at: Pos2, name: &str, on_id: P) -> bool {
    let on = ctx.get_param(on_id) > 0.5;
    let font = wide(ui.ctx(), 11.0);
    ui.painter().text(at, Align2::LEFT_TOP, name, font, INK);
    let r = Rect::from_min_size(at + vec2(1.0, 38.0), vec2(38.0, 17.0));
    lamp(ui.painter(), at + vec2(20.0, 27.0), on);
    if button(ui, r, name, on) {
        set(ctx, on_id, if on { 0.0 } else { 1.0 });
    }
    text(ui.painter(), r.center_bottom() + vec2(0.0, 6.0), Align2::CENTER_TOP, if on { "ON" } else { "OFF" }, 11.0, INK_SOFT);
    on
}

fn section(ui: &mut Ui, ctx: &Ctx, touched: &mut Touched, at: Pos2, name: &str, on_id: P, knobs: &[Knob]) {
    let on = switch(ui, ctx, at, name, on_id);
    for (n, Knob(id, label)) in knobs.iter().enumerate() {
        let c = at + vec2(118.0 + n as f32 * 122.0, 46.0);
        let full = format!("{name} {label}");
        knob(ui, ctx, touched, c, 25.0, *id, label, &full, on);
    }
}

fn reverb(ui: &mut Ui, ctx: &Ctx, touched: &mut Touched, at: Pos2) {
    let on = switch(ui, ctx, at, "REVERB", P::ReverbOn);
    let space = (ctx.get_param(P::Space) * 2.0).round() as usize;
    for (n, name) in ["PLATE", "HALL", "CLOUD"].into_iter().enumerate() {
        let r = Rect::from_min_size(at + vec2(100.0 + n as f32 * 52.0, 38.0), vec2(38.0, 17.0));
        lamp(ui.painter(), r.center_top() - vec2(0.0, 11.0), on && n == space);
        if button(ui, r, name, n == space) && n != space {
            set(ctx, P::Space, n as f64 / 2.0);
            // The new space starts empty, so there is nothing left to hold.
            set(ctx, P::Hold, 0.0);
        }
        text(ui.painter(), r.center_bottom() + vec2(0.0, 6.0), Align2::CENTER_TOP, name, 11.0, INK);
    }
    let knobs = [
        (P::PreDelay, "PRE-DELAY"),
        (P::Size, "SIZE"),
        (P::Decay, "DECAY"),
        (P::Tone, "TONE"),
        (P::LowCut, "LOW CUT"),
        (P::Modulation, "MOD"),
        (P::Shimmer, "SHIMMER"),
        (P::ReverbMix, "MIX"),
    ];
    for (n, (id, label)) in knobs.into_iter().enumerate() {
        let c = at + vec2(304.0 + n as f32 * 96.0, 46.0);
        knob(ui, ctx, touched, c, 25.0, id, label, &format!("REVERB {label}"), on);
    }
    let held = ctx.get_param(P::Hold) > 0.5;
    let r = Rect::from_min_size(at + vec2(1064.0, 36.0), vec2(62.0, 22.0));
    lamp(ui.painter(), r.center_top() - vec2(0.0, 11.0), on && held);
    if held && ctx.get_param(P::ReverbOn) < 0.5 {
        // Switching the reverb off lets go.
        set(ctx, P::Hold, 0.0);
    } else if button(ui, r, "HOLD", held) && on {
        set(ctx, P::Hold, if held { 0.0 } else { 1.0 });
    }
    text(ui.painter(), r.center_bottom() + vec2(0.0, 6.0), Align2::CENTER_TOP, "HOLD", 12.0, INK);
}

/// Seconds as on a tape counter.
fn clock(secs: f32) -> String {
    let tenths = (secs * 10.0) as u32;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

fn loops(ui: &mut Ui, ctx: &Ctx, touched: &mut Touched, at: Pos2) {
    let params = ctx.params();
    let link = &params.looper;
    let now = link.status();
    let font = wide(ui.ctx(), 11.0);
    ui.painter().text(at, Align2::LEFT_TOP, "LOOPER", font, INK);

    // These two act when they go down, not when they come up.
    let color = match now.mode {
        Mode::Layering | Mode::Armed => AMBER,
        Mode::Playing => GLOW,
        _ => LAMP,
    };
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    let r = Rect::from_min_size(at + vec2(1.0, 36.0), vec2(84.0, 24.0));
    lamp_in(ui.painter(), r.center_top() - vec2(0.0, 11.0), !matches!(now.mode, Mode::Empty | Mode::Stopped), color);
    if push(ui, r, "LOOP", false).contains_pointer() && pressed {
        link.tap(clicked());
    }
    text(ui.painter(), r.center_bottom() + vec2(0.0, 6.0), Align2::CENTER_TOP, "LOOP", 12.0, INK);
    if HAS_KEYS {
        text(ui.painter(), r.center_bottom() + vec2(0.0, 21.0), Align2::CENTER_TOP, "SPACE", 11.0, INK_SOFT);
    }

    let r = Rect::from_min_size(at + vec2(112.0, 36.0), vec2(62.0, 24.0));
    let layering = now.mode == Mode::Layering;
    let can_layer = layering || (now.mode == Mode::Playing && now.layers < MAX_LAYERS);
    lamp_in(ui.painter(), r.center_top() - vec2(0.0, 11.0), layering, AMBER);
    if push(ui, r, "LAYER", layering).contains_pointer() && pressed && can_layer {
        link.layer(clicked());
    }
    if !can_layer {
        ui.painter().rect_filled(r.expand(1.8), 3.0, Color32::from_rgba_unmultiplied(169, 176, 186, 150));
    }
    let ink = if can_layer { INK } else { steel(0.42) };
    text(ui.painter(), r.center_bottom() + vec2(0.0, 6.0), Align2::CENTER_TOP, "LAYER", 12.0, ink);
    if HAS_KEYS {
        text(ui.painter(), r.center_bottom() + vec2(0.0, 21.0), Align2::CENTER_TOP, "L", 11.0, INK_SOFT);
    }

    counter(ui, &now, link.note(), color, Rect::from_min_size(at + vec2(204.0, 8.0), vec2(412.0, 88.0)));

    let taking = matches!(now.mode, Mode::Recording | Mode::Layering);
    let some = now.layers > 0;
    let quiet = !taking && !link.busy();
    let buttons = [
        ("UNDO", now.can_undo),
        ("CLEAR", some || taking),
        ("SAVE", some && quiet),
        ("LOAD", quiet),
    ];
    for (n, (name, usable)) in buttons.into_iter().enumerate() {
        let r = Rect::from_min_size(at + vec2(652.0 + n as f32 * 88.0, 36.0), vec2(62.0, 22.0));
        if button(ui, r, name, false) && usable {
            match name {
                "UNDO" => link.undo(),
                "CLEAR" => link.clear(),
                _ => looper::choose_file(ctx.params(), name == "SAVE"),
            }
        }
        if !usable {
            ui.painter().rect_filled(r.expand(1.8), 3.0, Color32::from_rgba_unmultiplied(169, 176, 186, 150));
        }
        let ink = if usable { INK } else { steel(0.42) };
        text(ui.painter(), r.center_bottom() + vec2(0.0, 6.0), Align2::CENTER_TOP, name, 12.0, ink);
    }
    knob(ui, ctx, touched, at + vec2(1095.0, 46.0), 25.0, P::LoopLevel, "LEVEL", "Loop level", true);
}

/// The looper's own little display.
fn counter(ui: &Ui, now: &looper::Status, note: Option<String>, color: Color32, r: Rect) {
    let p = ui.painter();
    p.rect_filled(r.expand(4.0), 5.0, steel(0.36));
    p.rect_filled(r.expand(2.5), 4.0, steel(0.12));
    p.rect_filled(r, 2.0, GLASS);
    let words = match now.mode {
        Mode::Empty if HAS_KEYS => "TAP SPACE TO RECORD",
        Mode::Empty => "PRESS LOOP TO RECORD",
        Mode::Armed => "PLAY TO START",
        Mode::Recording => "RECORDING",
        Mode::Playing => "LOOPING",
        Mode::Layering => "LAYERING",
        Mode::Stopped => "STOPPED",
    };
    let (left, right) = (r.left() + 18.0, r.right() - 18.0);
    let ink = if matches!(now.mode, Mode::Empty | Mode::Stopped) { GLOW } else { color };
    p.text(pos2(left, r.top() + 24.0), Align2::LEFT_CENTER, words, wide(ui.ctx(), 14.0), ink);
    let time = match now.mode {
        Mode::Empty | Mode::Armed => String::new(),
        Mode::Recording => clock(now.length),
        _ => format!("{} / {}", clock(now.position), clock(now.length)),
    };
    text(p, pos2(right, r.top() + 24.0), Align2::RIGHT_CENTER, &time, 15.0, GLOW);

    let bar = Rect::from_min_max(pos2(left, r.top() + 44.0), pos2(right, r.top() + 52.0));
    p.rect_filled(bar, 1.0, GLOW_DIM);
    let part = if now.mode == Mode::Recording { 1.0 } else { now.position / now.length.max(0.001) };
    if !matches!(now.mode, Mode::Empty | Mode::Armed) {
        p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * part.clamp(0.0, 1.0), bar.height())), 1.0, color);
    }

    let layers = match now.layers {
        0 => String::new(),
        1 => "1 LAYER".into(),
        MAX_LAYERS => format!("{MAX_LAYERS} LAYERS, FULL"),
        n => format!("{n} LAYERS"),
    };
    let low = r.top() + 69.0;
    text(p, pos2(left, low), Align2::LEFT_CENTER, &layers, 12.0, GLOW.gamma_multiply(0.8));
    // What the buttons do next, unless there is news about a file.
    let (tap, layer) = if HAS_KEYS { ("SPACE", "L") } else { ("LOOP", "LAYER") };
    let next = match now.mode {
        Mode::Empty => None,
        Mode::Armed => Some(format!("{tap} TO CANCEL")),
        Mode::Recording => Some(format!("{tap} TO LOOP")),
        Mode::Playing if now.layers == MAX_LAYERS => Some(format!("{tap} TO STOP")),
        Mode::Playing => Some(format!("{tap} TO STOP, {layer} TO ADD")),
        Mode::Layering => Some(format!("{tap} TO STOP, {layer} TO KEEP")),
        Mode::Stopped => Some(format!("{tap} TO PLAY")),
    };
    if let Some(note) = note.or(next) {
        let p = p.with_clip_rect(Rect::from_min_max(pos2(left + 130.0, r.top()), r.max));
        text(&p, pos2(right, low), Align2::RIGHT_CENTER, &note, 12.0, GLOW);
    }
}

#[cfg(all(target_os = "macos", feature = "standalone", not(any(feature = "clap", feature = "vst3"))))]
const HAS_KEYS: bool = true;
#[cfg(not(all(target_os = "macos", feature = "standalone", not(any(feature = "clap", feature = "vst3")))))]
const HAS_KEYS: bool = false;

/// When the mouse button went down, as exactly as can be known.
fn clicked() -> Instant {
    #[cfg(all(target_os = "macos", feature = "standalone", not(any(feature = "clap", feature = "vst3"))))]
    if let Some(when) = crate::keys::clicked() {
        return when;
    }
    Instant::now()
}

const MARKS: [f32; 8] = [-50.0, -40.0, -30.0, -20.0, -12.0, -6.0, -3.0, 0.0];
const SEGMENTS: usize = 32;

/// Where a level sits on the meter, 0 to 1. The top end gets more room.
fn place(db: f32) -> f32 {
    let last = MARKS.len() - 1;
    match MARKS.iter().position(|m| db < *m) {
        Some(0) => 0.0,
        Some(n) => (n as f32 - 1.0 + (db - MARKS[n - 1]) / (MARKS[n] - MARKS[n - 1])) / last as f32,
        None => 1.0,
    }
}

fn meter(ui: &Ui, ctx: &Ctx, id: P, name: &str, r: Rect) {
    let level = place(20.0 * ctx.get_meter(id).max(1e-6).log10());
    // Jumps up at once and falls back slowly, like the real ones.
    let key = Id::unique(("meter", name));
    let dt = ui.input(|i| i.stable_dt).min(0.1);
    let shown = ui.data(|d| d.get_temp::<f32>(key).unwrap_or(0.0));
    let shown = level.max(shown - dt * 1.1);
    ui.data_mut(|d| d.insert_temp(key, shown));

    let p = ui.painter();
    text(p, pos2(r.left() - 9.0, r.center().y), Align2::RIGHT_CENTER, name, 11.0, GLOW);
    let w = r.width() / SEGMENTS as f32;
    for n in 0..SEGMENTS {
        let spot = (n as f32 + 0.5) / SEGMENTS as f32;
        let hot = spot > place(-3.0);
        let c = match (shown > spot, hot) {
            (true, false) => GLOW,
            (true, true) => HOT,
            (false, false) => GLOW_DIM,
            (false, true) => HOT_DIM,
        };
        let s = Rect::from_min_size(pos2(r.left() + n as f32 * w, r.top()), vec2(w - 2.0, r.height()));
        p.rect_filled(s, 0.5, c);
    }
}

fn display(ui: &Ui, ctx: &Ctx, touched: &Touched, r: Rect) {
    let p = ui.painter();
    p.rect_filled(r.expand(4.0), 5.0, steel(0.36));
    p.rect_filled(r.expand(2.5), 4.0, steel(0.12));
    p.rect_filled(r, 2.0, GLASS);

    let left = r.left() + 34.0;
    let bars = 495.0;
    for (n, (id, name)) in [(P::MeterIn, "IN"), (P::MeterLeft, "L"), (P::MeterRight, "R")].into_iter().enumerate() {
        let gap = if n == 0 { 0.0 } else { 19.0 };
        let y = r.top() + 20.0 + n as f32 * 21.0 + gap;
        meter(ui, ctx, id, name, Rect::from_min_size(pos2(left, y), vec2(bars, 13.0)));
    }
    let p = ui.painter();
    for m in MARKS {
        let x = left + bars * place(m);
        text(p, pos2(x, r.top() + 46.5), Align2::CENTER_CENTER, &format!("{:.0}", m.abs()), 9.5, GLOW.gamma_multiply(0.65));
    }

    let split = left + bars + 22.0;
    p.vline(split, r.top() + 12.0..=r.bottom() - 12.0, Stroke::new(1.0, GLOW_DIM));
    let mid = (split + r.right()) / 2.0;
    let (name, value) = match &touched.0 {
        Some((n, v)) => (n.as_str(), v.as_str()),
        None => ("STEREO", "READY"),
    };
    text(p, pos2(mid, r.top() + 30.0), Align2::CENTER_CENTER, name, 11.5, GLOW.gamma_multiply(0.8));
    p.text(pos2(mid, r.center().y + 9.0), Align2::CENTER_CENTER, value, wide(ui.ctx(), 19.0), GLOW);
    // A faint reflection across the glass.
    fade(p, Rect::from_min_max(r.min, pos2(r.right(), r.top() + r.height() * 0.42)), Color32::from_white_alpha(16), Color32::from_white_alpha(3));
}

pub fn draw(ui: &mut Ui, ctx: &Ctx) {
    let all = Rect::from_min_size(ui.max_rect().min, vec2(SIZE.0 as f32, SIZE.1 as f32));
    let o = all.min.to_vec2();
    let at = |x: f32, y: f32| pos2(x, y) + o;
    case(ui.painter(), all);
    let mut touched = Touched::default();
    #[cfg(all(target_os = "macos", feature = "standalone", not(any(feature = "clap", feature = "vst3"))))]
    crate::keys::listen(ctx.params());

    // Name and guitar input. Asking for the wide font once first means the
    // name never shows in the plain one.
    wide(ui.ctx(), 1.0);
    let big = wide(ui.ctx(), 28.0);
    let small = wide(ui.ctx(), 9.8);
    ui.painter().text(at(41.5, 18.0), Align2::LEFT_TOP, "AZUL", big, INK);
    ui.painter().text(at(43.0, 57.0), Align2::LEFT_TOP, "GUITAR STUDIO", small, INK_SOFT);
    text(ui.painter(), at(96.0, 149.0), Align2::CENTER_CENTER, "GUITAR IN", 11.0, INK_SOFT);
    let source = (ctx.get_param(P::Source) * 2.0).round() as usize;
    for (n, name) in ["1", "2", "1+2"].into_iter().enumerate() {
        let r = Rect::from_min_size(at(44.0 + n as f32 * 38.0, 107.0), vec2(28.0, 14.0));
        lamp(ui.painter(), r.center_top() - vec2(0.0, 8.0), n == source);
        if button(ui, r, name, n == source) {
            set(ctx, P::Source, n as f64 / 2.0);
        }
        text(ui.painter(), r.center_bottom() + vec2(0.0, 2.0), Align2::CENTER_TOP, name, 11.0, INK);
    }

    // Everything with a knob comes before the display, which shows its value.
    knob(ui, ctx, &mut touched, at(1028.0, 62.0), 25.0, P::Input, "INPUT", "Input level", true);
    knob(ui, ctx, &mut touched, at(1134.0, 64.0), 36.0, P::Output, "VOLUME", "Volume", true);

    groove(ui.painter(), at(36.0, 164.0), at(1194.0, 164.0));
    section(ui, ctx, &mut touched, at(42.0, 178.0), "AMP", P::AmpOn, &[
        Knob(P::Body, "BODY"),
        Knob(P::Bass, "BASS"),
        Knob(P::Mid, "MID"),
        Knob(P::Treble, "TREBLE"),
    ]);
    groove(ui.painter(), at(666.0, 176.0), at(666.0, 290.0));
    section(ui, ctx, &mut touched, at(690.0, 178.0), "SYNTH", P::SynthOn, &[
        Knob(P::SynthBlend, "BLEND"),
        Knob(P::SynthSwell, "SWELL"),
    ]);
    groove(ui.painter(), at(36.0, 302.0), at(1194.0, 302.0));
    section(ui, ctx, &mut touched, at(42.0, 316.0), "CHORUS", P::ChorusOn, &[
        Knob(P::ChorusRate, "RATE"),
        Knob(P::ChorusDepth, "DEPTH"),
        Knob(P::ChorusMix, "MIX"),
        Knob(P::ChorusWidth, "WIDTH"),
    ]);
    groove(ui.painter(), at(666.0, 314.0), at(666.0, 428.0));
    section(ui, ctx, &mut touched, at(690.0, 316.0), "DELAY", P::DelayOn, &[
        Knob(P::Time, "TIME"),
        Knob(P::Repeats, "REPEATS"),
        Knob(P::DelayMix, "MIX"),
    ]);
    groove(ui.painter(), at(36.0, 440.0), at(1194.0, 440.0));
    reverb(ui, ctx, &mut touched, at(42.0, 454.0));

    groove(ui.painter(), at(36.0, 578.0), at(1194.0, 578.0));
    loops(ui, ctx, &mut touched, at(42.0, 592.0));

    display(ui, ctx, &touched, Rect::from_min_max(at(190.0, 24.0), at(964.0, 142.0)));
    // The meters move on their own, so keep drawing.
    ui.ctx().request_repaint();
}
