//! The welcome window (Help ▸ Welcome, and on a start that opens no project): where to start,
//! what was open before and where to learn. Three columns of lines, `welcome.<column>.<n>`, each
//! of which runs a command that is in the menus too, through the same question about unsaved
//! work, or opens a link. Arrows move the highlight, Enter opens what it is on, Escape closes.
//!
//! Whether it is open is the engine's to say (`view.welcome` in `engine.inspect`), and whether it
//! shows on start is a preference (`show_welcome`).

use std::borrow::Cow;
use std::sync::Arc;

use egui::{Align2, Key, Rect, Ui, pos2, vec2};
use loopcraft_engine::{LINKS, prefs, songs, templates};
use serde_json::{Value, json};

use crate::theme as t;
use crate::{LoopcraftApp, pickers, settings, widgets};

const SIZE: egui::Vec2 = vec2(840.0, 420.0);
const HEAD: f32 = 44.0;
const TITLE: f32 = 22.0;
const FOOT: f32 = 28.0;
/// A line that is a name, and one with what it is under the name.
const ROW: f32 = 26.0;
const TALL: f32 = 40.0;
/// The columns: the id their lines go under, their title and their share of the width.
const COLUMNS: [(&str, &str, f32); 3] = [("start", "START", 0.26), ("recent", "RECENT", 0.36), ("learn", "LEARN", 0.38)];
/// The links of the Learn column, by their id in [`LINKS`]: the manual, the community, the website.
const LEARN: [&str; 3] = ["help.tutorials", "help.discord", "help.website"];

/// What a line does.
enum Go {
    /// A menu command, asked about unsaved work as the menu asks.
    Run(&'static str, Value),
    /// A recent project by its place in the list, and whether its file is still there.
    Recent(usize, bool),
    Link(&'static str),
}

struct Entry {
    name: Cow<'static, str>,
    /// Beside the name, or under it on a tall line.
    detail: Cow<'static, str>,
    tall: bool,
    dim: bool,
    go: Go,
}

fn entry(name: impl Into<Cow<'static, str>>, detail: impl Into<Cow<'static, str>>, go: Go) -> Entry {
    Entry { name: name.into(), detail: detail.into(), tall: false, dim: false, go }
}

fn columns() -> [Vec<Entry>; 3] {
    let mut start = vec![entry("New empty project", "", Go::Run("file.new", json!({})))];
    start.extend(templates::TEMPLATES.iter().map(|template| entry(template.title, "", Go::Run("file.newFromTemplate", json!({"template": template.id})))));
    start.push(entry("Open…", "", Go::Run("file.open", json!({}))));

    let recent = prefs::recent_projects().into_iter().enumerate().map(|(n, path)| {
        let (file, there) = (std::path::Path::new(&path), std::path::Path::new(&path).is_file());
        let name = file.file_stem().map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
        let folder = file.parent().map_or_else(String::new, |folder| folder.to_string_lossy().into_owned());
        Entry { dim: !there, ..entry(name, if there { folder } else { "no longer there".into() }, Go::Recent(n, there)) }
    });

    let demos = songs::DEMOS.iter().map(|demo| Entry { tall: true, ..entry(demo.title, demo.about, Go::Run("file.openDemo", json!({"name": demo.id}))) });
    let links = LEARN.iter().filter_map(|id| LINKS.iter().find(|link| link.0 == *id)).map(|(_, label, url)| entry(*label, "", Go::Link(url)));
    [start, recent.collect(), demos.chain(links).collect()]
}

fn hint(entry: &Entry) -> Cow<'static, str> {
    match &entry.go {
        Go::Run("file.new", _) => "Start a new project".into(),
        Go::Run("file.open", _) => "Open a project from disk".into(),
        Go::Run("file.newFromTemplate", _) => format!("Start a new project from the template {}", entry.name).into(),
        Go::Run(..) => format!("Open the demo song {}: {}", entry.name, entry.detail).into(),
        Go::Recent(_, true) => format!("Open {}", entry.name).into(),
        Go::Recent(_, false) => "The file is no longer there: click to take it off the list".into(),
        Go::Link(url) => format!("Opens {url} in the browser").into(),
    }
}

/// Does what the line stands for. The window has done its part once a project opens, or the
/// question about unsaved work is up.
fn go(app: &mut LoopcraftApp, ctx: &egui::Context, entry: &Entry) {
    let before = app.session.project.clone();
    match &entry.go {
        Go::Run(command, params) => app.invoke_with(command, params.clone()),
        Go::Recent(n, true) => app.invoke_with("file.recent", json!({"index": n})),
        // One that is gone is taken off the list, and the hint bar says so.
        Go::Recent(n, false) => drop(app.exec("file.recent", json!({"index": n}))),
        Go::Link(url) => ctx.open_url(egui::OpenUrl::new_tab(*url)),
    }
    // A new project over one that is as new changes nothing, and is still what was asked for:
    // these always run their command, which leaves the hint bar clear when it went well.
    let ran = !matches!(&entry.go, Go::Run("file.open", _) | Go::Recent(_, false) | Go::Link(_)) && app.status.is_empty();
    if app.confirm.is_some() || ran || !Arc::ptr_eq(&before, &app.session.project) {
        app.session.view.welcome = false;
    }
}

/// Where the highlight goes for an arrow key: up and down its column, left and right to the same
/// line of the next column that has lines.
fn moved(at: (usize, usize), (across, down): (isize, isize), lens: [usize; 3]) -> (usize, usize) {
    let mut column = at.0;
    if across != 0 {
        let mut next = column.checked_add_signed(across);
        while let Some(n) = next.filter(|n| lens.get(*n) == Some(&0)) {
            next = n.checked_add_signed(across);
        }
        column = next.filter(|n| *n < lens.len()).unwrap_or(column);
    }
    let last = lens.get(column).map_or(0, |len| len.saturating_sub(1));
    (column, at.1.saturating_add_signed(down).min(last))
}

pub fn show(app: &mut LoopcraftApp, ctx: &egui::Context, workspace: Rect, frame: egui::Frame) {
    if !app.session.view.welcome {
        return;
    }
    let id = egui::Id::unique("welcome");
    let columns = columns();
    let lens = [columns[0].len(), columns[1].len(), columns[2].len()];
    let mut at: (usize, usize) = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    for (key, step) in [(Key::ArrowUp, (0, -1)), (Key::ArrowDown, (0, 1)), (Key::ArrowLeft, (-1, 0)), (Key::ArrowRight, (1, 0))] {
        if app.keyed(ctx, id, key) {
            at = moved(at, step, lens);
        }
    }
    let mut chosen = app.entered(ctx, id).then_some(at);
    let open = widgets::window(app, ctx, id, "Welcome", workspace.center() - SIZE / 2.0, workspace, frame, |app, ui| {
        if let Some(clicked) = body(app, ui, &columns, at) {
            (at, chosen) = (clicked, Some(clicked));
        }
    });
    ctx.data_mut(|d| d.insert_temp(id, at));
    app.session.view.welcome = open;
    if let Some(entry) = chosen.and_then(|(column, line)| columns.get(column)?.get(line)) {
        go(app, ctx, entry);
    }
}

/// Paints the window and returns the line that was clicked.
fn body(app: &mut LoopcraftApp, ui: &mut Ui, columns: &[Vec<Entry>; 3], at: (usize, usize)) -> Option<(usize, usize)> {
    let area = pickers::well(ui, SIZE);
    let p = ui.painter().clone();
    p.text(area.left_top(), Align2::LEFT_TOP, "LoopCraft", t::display(26.0), t::ACCENT());
    let version = concat!("Version ", env!("CARGO_PKG_VERSION"));
    p.text(pos2(area.right(), area.top() + 10.0), Align2::RIGHT_TOP, version, t::font(12.0), t::TEXT_DIM());

    let mut clicked = None;
    let mut left = area.left();
    for (n, ((id, title, share), entries)) in COLUMNS.into_iter().zip(columns).enumerate() {
        let column = Rect::from_min_max(pos2(left, area.top() + HEAD), pos2(left + area.width() * share - 12.0, area.bottom() - FOOT));
        left += area.width() * share;
        p.text(column.left_top() + vec2(8.0, 0.0), Align2::LEFT_TOP, title, t::display(11.0), t::TEXT_DIM());
        let mut y = column.top() + TITLE;
        if entries.is_empty() {
            widgets::label(
                &p,
                Rect::from_min_size(pos2(column.left() + 8.0, y), vec2(column.width() - 8.0, ROW)),
                "Nothing opened or saved yet",
                12.0,
                t::TEXT_DIM(),
            );
        }
        for (line, entry) in entries.iter().enumerate() {
            let rect = Rect::from_min_size(pos2(column.left(), y), vec2(column.width(), if entry.tall { TALL } else { ROW }));
            y = rect.bottom();
            if pickers::row(app, ui, &format!("welcome.{id}.{line}"), rect, at == (n, line), &hint(entry)).clicked() {
                clicked = Some((n, line));
            }
            let inner = rect.shrink2(vec2(8.0, 0.0));
            let color = if entry.dim { t::TEXT_DIM() } else { t::TEXT() };
            if entry.tall {
                let (name, detail) = inner.shrink2(vec2(0.0, 4.0)).split_top_bottom_at_fraction(0.5);
                widgets::label(&p, name, &entry.name, 12.5, color);
                widgets::label(&p, detail, &entry.detail, 11.0, t::TEXT_DIM());
            } else {
                let name = p.with_clip_rect(inner).text(inner.left_center(), Align2::LEFT_CENTER, &*entry.name, t::font(12.5), color);
                let detail = inner.with_min_x(name.right() + 12.0);
                p.with_clip_rect(detail).text(detail.right_center(), Align2::RIGHT_CENTER, &*entry.detail, t::font(11.0), t::TEXT_DIM());
            }
        }
    }

    let foot = Rect::from_min_max(pos2(area.left() + 6.0, area.bottom() - 20.0), area.max);
    let shown = json!({"show_welcome": prefs::welcome(false)});
    settings::toggle(app, ui, "welcome.onStart", foot, "show_welcome", &shown, "Show this window when LoopCraft starts without a project");
    widgets::label(&p, foot.with_min_x(foot.left() + 28.0), "Show welcome on start", 12.0, t::TEXT());
    clicked
}
