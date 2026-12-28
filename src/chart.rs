//! Benchmark results and small live graphs.
use crate::{
    bench::{self, Run, Runs},
    theme::{self, pal},
};
use egui::{self, Color32, Rect, RichText, Sense, Ui, vec2};

pub fn results(ui: &mut Ui, runs: &Runs) {
    let (before, after) = (runs.before.as_ref().and_then(Run::stats), runs.after.as_ref().and_then(Run::stats));
    if before.is_none() && after.is_none() {
        return;
    }
    let fps = |v: Option<f32>| v.map_or("No recording".into(), |v| format!("{v:.0}"));
    egui::Grid::new("results").num_columns(4).spacing(vec2(44.0, 8.0)).show(ui, |ui| {
        ui.label("");
        for (name, color) in [("Before", pal().before), ("After", pal().after)] {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                ui.painter().rect_filled(rect.shrink2(vec2(0.0, 5.0)), 2.0, color);
                ui.label(RichText::new(name).color(pal().muted));
            });
        }
        ui.label(RichText::new("Change").color(pal().muted));
        ui.end_row();
        type Pick = fn(bench::Stats) -> f32;
        let rows: [(&str, Pick); 3] = [
            ("Average FPS", |s| s.average),
            ("Slowest 1% FPS", |s| s.low),
            ("Longest frame, ms", |s| s.worst_ms),
        ];
        for (name, pick) in rows {
            let (b, a) = (before.map(pick), after.map(pick));
            ui.label(name);
            for v in [b, a] {
                ui.label(RichText::new(fps(v)).font(theme::figure(22.0)));
            }
            let change = b.zip(a).map_or(String::new(), |(b, a)| format!("{:+.0}%", (a / b - 1.0) * 100.0));
            ui.label(RichText::new(change).font(theme::figure(22.0)));
            ui.end_row();
        }
    });
    ui.add_space(14.0);
    ui.label("Time per frame. Lower and flatter is better.");
    let series: Vec<_> = [("Before", &runs.before, pal().before), ("After", &runs.after, pal().after)]
        .into_iter()
        .filter_map(|(name, run, color)| Some((name, run.as_ref()?.slots(400), color)))
        .collect();
    frame_chart(ui, &series);
}

/// Frame time over time, with a crosshair that reads out both runs.
fn frame_chart(ui: &mut Ui, series: &[(&str, Vec<[f64; 2]>, Color32)]) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 210.0), Sense::hover());
    let plot = egui::Rect::from_min_max(rect.min + vec2(48.0, 8.0), rect.max - vec2(4.0, 24.0));
    let points = || series.iter().flat_map(|(_, p, _)| p);
    let end = points().map(|p| p[0]).fold(1.0, f64::max);
    let mut sorted: Vec<f64> = points().map(|p| p[1]).collect();
    sorted.sort_by(f64::total_cmp);
    // One huge hitch must not flatten the rest. Its true length is in the table.
    let typical = sorted.get(sorted.len() / 2).copied().unwrap_or(10.0);
    let top = sorted.last().copied().unwrap_or(10.0).min(typical * 4.0).max(4.0);
    let step = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0].into_iter().find(|s| top / s <= 5.0).unwrap_or(500.0);
    let at = |p: &[f64; 2]| {
        egui::pos2(
            egui::lerp(plot.x_range(), (p[0] / end) as f32),
            egui::lerp(plot.bottom()..=plot.top(), (p[1].min(top) / top) as f32),
        )
    };
    let small = egui::FontId::proportional(12.0);
    let painter = ui.painter();
    for i in 0..=(top / step) as u32 {
        let ms = f64::from(i) * step;
        let y = at(&[0.0, ms]).y;
        painter.hline(plot.x_range(), y, egui::Stroke::new(1.0, pal().line));
        painter.text(egui::pos2(plot.left() - 8.0, y), egui::Align2::RIGHT_CENTER, format!("{ms} ms"), small.clone(), pal().muted);
    }
    for (x, align, text) in [
        (plot.left(), egui::Align2::LEFT_TOP, "0 s".to_owned()),
        (plot.right(), egui::Align2::RIGHT_TOP, format!("{end:.0} s")),
    ] {
        painter.text(egui::pos2(x, plot.bottom() + 6.0), align, text, small.clone(), pal().muted);
    }
    for (_, points, color) in series {
        painter.add(egui::Shape::line(points.iter().map(at).collect(), egui::Stroke::new(2.0, *color)));
    }
    if let Some(pos) = response.hover_pos().filter(|p| plot.contains(*p)) {
        painter.vline(pos.x, plot.y_range(), egui::Stroke::new(1.0, pal().muted));
        let time = f64::from((pos.x - plot.left()) / plot.width()) * end;
        response.on_hover_ui_at_pointer(|ui| {
            ui.label(RichText::new(format!("{time:.0} s")).color(pal().muted));
            for (name, points, _) in series {
                if let Some(p) = points.iter().min_by(|a, b| (a[0] - time).abs().total_cmp(&(b[0] - time).abs())) {
                    ui.label(format!("{name}: {:.1} ms, {:.0} FPS", p[1], 1000.0 / p[1].max(0.01)));
                }
            }
        });
    }
}

/// Last minute of a percentage as a plain line.
pub fn trend(painter: &egui::Painter, rect: Rect, values: impl ExactSizeIterator<Item = f32>) {
    const SLOTS: f32 = 59.0;
    let first = SLOTS + 1.0 - values.len() as f32;
    let points: Vec<_> = values
        .enumerate()
        .map(|(i, v)| {
            let x = rect.left() + rect.width() * (first + i as f32) / SLOTS;
            egui::pos2(x, egui::lerp(rect.bottom() - 1.0..=rect.top() + 1.0, (v / 100.0).clamp(0.0, 1.0)))
        })
        .collect();
    painter.hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, pal().line));
    if points.len() > 1 {
        painter.add(egui::Shape::line(points, egui::Stroke::new(1.5, pal().mark)));
    }
}
