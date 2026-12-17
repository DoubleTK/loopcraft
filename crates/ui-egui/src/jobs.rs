//! The render strip: a small panel in the corner of the workspace, there while an export or a
//! bounce runs in the background and until what it came to has been read. A running job has a
//! bar, what it is at, how long it has been at it and Cancel (`jobs.<id>.cancel`); one that has
//! ended says so, with its folder (`jobs.done.<id>.reveal` shows the file there) or why it failed,
//! until it is dismissed (`jobs.done.<id>.dismiss`). The jobs themselves are the session's
//! (`jobs` in `inspect`, `job.list`): this carries them on once a frame and draws them.

use egui::{Rect, Sense, pos2, vec2};
use loopcraft_engine::jobs::Finished;
use serde_json::Value;

use crate::theme as t;
use crate::widgets;
use crate::{LoopcraftApp, browser};

const WIDTH: f32 = 400.0;
const ROW: f32 = 50.0;
const PAD: f32 = 8.0;
/// Seconds a job that ended well stays up by itself; one that failed stays until dismissed.
const SHOWN_SECS: f64 = 20.0;

#[derive(Default)]
pub(crate) struct State {
    /// How many ended jobs have been taken up as notices.
    told: u64,
    /// Jobs that have ended and not been dismissed, each with when it ended.
    notices: Vec<(Finished, f64)>,
    /// When each running job was first seen.
    started: Vec<(u64, f64)>,
    /// What was asked for while jobs ran and waits for them (opening another project, leaving).
    pub after: Option<(String, Value)>,
}

/// The file a finished job is shown by: the one it wrote, or the first of several.
fn file_of(result: &Value) -> Option<&str> {
    result["path"].as_str().or_else(|| result["files"][0].as_str())
}

pub(crate) fn show(app: &mut LoopcraftApp, ctx: &egui::Context, workspace: Rect) {
    app.session.poll_jobs();
    let now = app.now;
    let running = if app.session.jobs.busy() { app.session.jobs() } else { Vec::new() };
    let jobs = &app.session.jobs;
    let fresh = (jobs.ended - app.jobs.told).min(jobs.finished.len() as u64) as usize;
    app.jobs.told = jobs.ended;
    app.jobs.notices.extend(jobs.finished.iter().skip(jobs.finished.len() - fresh).map(|ended| (ended.clone(), now)));
    app.jobs.notices.retain(|(ended, at)| ended.result.is_err() || now - at < SHOWN_SECS);
    app.jobs.started.retain(|(id, _)| running.iter().any(|job| job.id == *id));
    if running.is_empty()
        && let Some((id, params)) = app.jobs.after.take()
    {
        app.invoke_with(&id, params);
    }
    let rows = running.len() + app.jobs.notices.len();
    if rows == 0 {
        return;
    }
    // A worker's progress shows as it goes, and where there are no threads a frame is what moves a job.
    if running.is_empty() {
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
    } else {
        ctx.request_repaint();
    }
    let size = vec2(WIDTH, rows as f32 * ROW + PAD);
    let panel = Rect::from_min_size(workspace.max - size - vec2(12.0, 12.0), size);
    egui::Area::new(egui::Id::unique("jobs")).order(egui::Order::Foreground).fixed_pos(panel.min).show(ctx, |ui| {
        ui.allocate_exact_size(size, Sense::hover());
        // The panel takes the clicks that land on it.
        ui.interact(panel, egui::Id::unique("jobs.panel"), Sense::CLICK);
        let p = ui.painter().clone();
        p.rect_filled(panel.translate(vec2(0.0, 3.0)).expand(2.0), 6.0, egui::Color32::from_black_alpha(46));
        p.rect_filled(panel, 4.0, t::WINDOW());
        p.rect_stroke(panel, 4.0, t::line(t::BORDER()), egui::StrokeKind::Inside);
        let mut rows = (0..).map(|n| Rect::from_min_size(panel.min + vec2(PAD, PAD + n as f32 * ROW), vec2(WIDTH - PAD * 2.0, ROW - PAD)));
        // A row's two lines, the lower one with room for buttons `keys` wide at its right.
        let lines = |row: Rect, keys: f32| {
            let (top, bottom) = row.split_top_bottom_at_y(row.top() + 18.0);
            let bottom = bottom.shrink2(vec2(0.0, 1.0));
            (top, Rect::from_min_max(bottom.min, pos2(bottom.right() - keys - 6.0, bottom.bottom())), bottom)
        };
        let key = |bottom: Rect, from_right: f32, width: f32| {
            Rect::from_min_max(pos2(bottom.right() - from_right - width, bottom.top()), pos2(bottom.right() - from_right, bottom.bottom()))
        };

        for (job, row) in running.iter().zip(&mut rows) {
            let began = match app.jobs.started.iter().find(|(id, _)| *id == job.id) {
                Some((_, began)) => *began,
                None => {
                    app.jobs.started.push((job.id, now));
                    now
                }
            };
            let (top, bar, bottom) = lines(row, 64.0);
            widgets::hit(app, ui, &format!("jobs.{}", job.id), top, Sense::hover(), &job.label);
            let elapsed = (now - began).max(0.0) as u32;
            let percent = if job.stage == "Rendering" { format!(" {:.0}%", job.progress * 100.0) } else { String::new() };
            let state = format!("{}{percent}  {}:{:02}", job.stage, elapsed / 60, elapsed % 60);
            p.text(top.right_center(), egui::Align2::RIGHT_CENTER, &state, t::font(11.0), t::TEXT_DIM());
            widgets::label(&p, Rect::from_min_max(top.min, top.max - vec2(130.0, 0.0)), &job.label, 12.0, t::TEXT());
            let bar = bar.shrink2(vec2(0.0, 6.0));
            widgets::sunken(&p, bar, 3.0, t::INSET_DARK());
            let done = Rect::from_min_size(bar.min, vec2(bar.width() * job.progress.clamp(0.0, 1.0), bar.height())).shrink(1.0);
            if done.width() > 0.0 {
                p.rect_filled(done, 2.0, t::ACCENT());
            }
            if widgets::text_button(
                app,
                ui,
                &format!("jobs.{}.cancel", job.id),
                key(bottom, 0.0, 64.0),
                "Cancel",
                false,
                "Stop this render: nothing is written and the project is left as it is",
            ) {
                let _ = app.session.cancel_jobs(Some(job.id));
            }
        }

        let mut dismissed = None;
        for ((ended, _), row) in app.jobs.notices.clone().iter().zip(&mut rows) {
            let id = format!("jobs.done.{}", ended.id);
            // (the heading and its colour, what is told under it, the file to show)
            let (title, color, detail, file) = match &ended.result {
                Ok(result) => {
                    let folder = file_of(result).and_then(|file| std::path::Path::new(file).parent()).map(|folder| folder.to_string_lossy().into_owned());
                    let detail = result["warning"].as_str().map(str::to_string).or(folder).unwrap_or_default();
                    (format!("{}: done", ended.label), t::TEXT(), detail, file_of(result))
                }
                Err(why) => (format!("{} failed", ended.label), t::RECORD(), why.clone(), None),
            };
            // The web build has no file manager to show anything in.
            let file = file.filter(|_| !cfg!(target_arch = "wasm32"));
            let (top, text, bottom) = lines(row, if file.is_some() { 204.0 } else { 64.0 });
            widgets::hit(app, ui, &id, top, Sense::hover(), &detail);
            widgets::label(&p, top, &title, 12.0, color);
            widgets::hit(app, ui, &format!("{id}.detail"), text, Sense::hover(), &detail);
            widgets::label(&p, text, &detail, 11.0, t::TEXT_DIM());
            if let Some(file) = file
                && widgets::text_button(
                    app,
                    ui,
                    &format!("{id}.reveal"),
                    key(bottom, 70.0, 134.0),
                    browser::REVEAL,
                    false,
                    "Open the folder with the file selected",
                )
                && let Err(e) = browser::reveal(file)
            {
                app.status = format!("{}: {e}", browser::REVEAL);
            }
            if widgets::text_button(app, ui, &format!("{id}.dismiss"), key(bottom, 0.0, 64.0), "Dismiss", false, "Take this notice away") {
                dismissed = Some(ended.id);
            }
        }
        app.jobs.notices.retain(|(ended, _)| Some(ended.id) != dismissed);
    });
}
