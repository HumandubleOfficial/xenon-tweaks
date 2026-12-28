//! The big panel on Home: every tweak as a cell, one row per group.
use crate::{
    theme::{self, pal},
    tweaks::{Group, Impact, Tweak},
};
use egui::{self, Align2, Color32, FontId, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

pub struct Cell<'a> {
    pub tweak: &'a Tweak,
    pub lit: bool,
    /// The chosen preset would switch this on.
    pub next: bool,
}

pub struct Motion {
    /// Seconds since the board last changed.
    pub age: f32,
    /// Seconds on the clock.
    pub now: f32,
    pub busy: bool,
    /// False when the user turned off animation in Windows.
    pub allowed: bool,
}

const LABEL: f32 = 104.0;
const COUNT: f32 = 84.0;
const ROW: f32 = 25.0;
const CELL: f32 = 15.0;
const GAP: f32 = 2.0;
const TITLE: f32 = 66.0;

fn weight(t: &Tweak) -> f32 {
    match t.impact {
        Impact::High => 3.0,
        Impact::Medium => 2.0,
        Impact::Low | Impact::Unproven => 1.0,
    }
}

/// Draws the title and the rows, and returns the group that was clicked. Expects the panel colour behind it.
pub fn show(ui: &mut Ui, cells: &[Cell], motion: &Motion) -> Option<Group> {
    let c = pal();
    let rows: Vec<(Group, Vec<&Cell>)> = Group::ALL
        .into_iter()
        .map(|g| (g, cells.iter().filter(|c| c.tweak.group == g).collect::<Vec<_>>()))
        .filter(|(_, r)| !r.is_empty())
        .collect();
    let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), TITLE + ROW * rows.len() as f32), Sense::click());
    let lit = cells.iter().filter(|c| c.lit).count();
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, format!("{lit} of {} tweaks on", cells.len())));

    // One unit for all rows, so their lengths can be compared.
    let track = area.width() - LABEL - COUNT;
    let unit = rows
        .iter()
        .map(|(_, r)| (track - GAP * (r.len() - 1) as f32) / r.iter().map(|c| weight(c.tweak)).sum::<f32>())
        .fold(f32::MAX, f32::min);
    let mut placed: Vec<(&Cell, Rect)> = Vec::with_capacity(cells.len());
    for (i, (_, row)) in rows.iter().enumerate() {
        let mut x = area.left() + LABEL;
        let y = area.top() + TITLE + ROW * i as f32 + (ROW - CELL) / 2.0;
        for cell in row {
            let rect = Rect::from_min_size(pos2(x, y), vec2(unit * weight(cell.tweak), CELL));
            x = rect.right() + GAP;
            placed.push((cell, rect));
        }
    }
    let hovered = response.hover_pos().and_then(|p| placed.iter().position(|(_, r)| r.expand2(vec2(GAP / 2.0, (ROW - CELL) / 2.0)).contains(p)));

    let p = ui.painter();
    let faint = c.on_slab.gamma_multiply(0.78);
    match hovered {
        Some(i) => {
            let cell = placed[i].0;
            let state = if cell.lit { "On" } else if cell.next { "Off. The chosen preset turns it on." } else { "Off" };
            p.text(area.left_top(), Align2::LEFT_TOP, cell.tweak.title, theme::figure(30.0), c.on_slab);
            p.text(area.left_top() + vec2(0.0, 37.0), Align2::LEFT_TOP, state, FontId::proportional(14.0), faint);
        }
        None => {
            let id = response.id.with("count");
            let shown = if motion.allowed { ui.ctx().animate_value_with_time(id, lit as f32, 0.9) } else { lit as f32 };
            let right = theme::counter(p, area.left_top() - vec2(0.0, 7.0), theme::figure(54.0), c.on_slab, shown);
            p.text(pos2(right + 12.0, area.top() + 40.0), Align2::LEFT_BOTTOM, format!("of {} tweaks on", cells.len()), theme::figure(24.0), c.on_slab);
        }
    }

    for (i, (group, row)) in rows.iter().enumerate() {
        let y = area.top() + TITLE + ROW * (i as f32 + 0.5);
        p.text(pos2(area.left(), y), Align2::LEFT_CENTER, group.name(), theme::heading(14.0), c.on_slab);
        let on = row.iter().filter(|c| c.lit).count();
        p.text(pos2(area.right(), y), Align2::RIGHT_CENTER, format!("{on} of {}", row.len()), FontId::proportional(14.0), faint);
    }

    let off = c.slab.lerp_to_gamma(Color32::BLACK, 0.28);
    for (i, (cell, rect)) in placed.iter().enumerate() {
        let id = response.id.with(cell.tweak.id);
        let hover = theme::ease(ui.ctx().animate_bool_with_time(id, hovered == Some(i), 0.12));
        let next = ui.ctx().animate_bool_with_time(id.with("next"), cell.next && !cell.lit, 0.22);
        // Cells turn over one after another, left to right and top to bottom.
        let delay = (rect.left() - area.left()) / area.width() * 0.5 + (rect.top() - area.top()) / area.height() * 0.22;
        let turn = if motion.allowed { ((motion.age - delay) / 0.34).clamp(0.0, 1.0) } else { 1.0 };
        let front = turn > 0.5;
        let idle = off.lerp_to_gamma(c.slab.lerp_to_gamma(c.lit, 0.42), next);
        let mut color = if cell.lit && front { c.lit } else { idle };
        if motion.busy && motion.allowed {
            let head = (motion.now * 0.75).fract() * 1.5 - 0.25;
            let near = 1.0 - (((rect.center().x - area.left()) / area.width() - head).abs() / 0.18).min(1.0);
            color = color.lerp_to_gamma(c.on_slab, near * 0.5);
        }
        let tall = if cell.lit { CELL * (2.0 * turn - 1.0).abs().max(0.08) } else { CELL };
        let body = Rect::from_center_size(rect.center(), vec2(rect.width(), tall + hover * 6.0));
        p.rect_filled(body, 1.5, color.lerp_to_gamma(c.on_slab, hover * 0.35));
    }
    let group = hovered.map(|i| placed[i].0.tweak.group);
    if group.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    group.filter(|_| response.clicked())
}
