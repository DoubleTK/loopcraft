//! The pattern selector's list: a line per pattern (`pattern.picker.<n>`) with its colour. A click
//! selects, a drag puts the pattern in another place, and a right-click opens the line's menu
//! (`pattern.picker.menu.<item>`, as `mergeWithNext`): rename, colour, clone, move, merge, split and delete.
//! Above the lines, which scroll in a long list, Find next empty and its no-naming variant.

use egui::{Rect, Sense, Stroke, vec2};
use serde_json::{Value, json};

use crate::theme as t;
use crate::{LoopcraftApp, widgets};

const MENU: &str = "pattern.picker.menu";
/// The entries of a line's menu that run a command on its pattern: label (its item id is that in
/// camel case, as in every menu) and command.
const ITEMS: [(&str, &str); 6] = [
    ("Clone", "pattern.clone"),
    ("Move up", "pattern.moveUp"),
    ("Move down", "pattern.moveDown"),
    ("Merge with next", "pattern.merge"),
    ("Split by channel", "pattern.splitByChannel"),
    ("Delete", "pattern.remove"),
];
/// The entries above the list (`pattern.picker.findNextEmpty`, …), which run as their shortcuts do.
const FIND: [(&str, &str); 2] = [("Find next empty", "pattern.nextEmpty"), ("Find next empty (no naming)", "pattern.nextEmptyNoName")];

/// The list that drops down from the selector's button, and the menu of the line right-clicked in it.
pub fn picker(app: &mut LoopcraftApp, button: &egui::Response) {
    let project = app.session.project.clone();
    let menu = button.id.with(MENU);
    let mut act: Option<(&str, Value)> = None;
    let mut asked = None;
    let mut find = None;
    egui::Popup::menu(button).show(|ui| {
        // The finds stay on top, however long the list under them.
        for (label, command) in FIND {
            if widgets::menu_item(app, ui, "pattern.picker", &widgets::menu_id(label), label, true) {
                find = Some(command);
                ui.close();
            }
        }
        ui.separator();
        let mut lines = Vec::with_capacity(project.patterns.len());
        let (mut dragged, mut dropped) = (None, false);
        let view = widgets::menu_scroll(ui, "pattern.picker", |ui| {
            for (i, pattern) in project.patterns.iter().enumerate() {
                // (The colour sits at the right end, where the row cuts its lettering off.)
                let row = widgets::MenuRow::new(pattern.name.as_str()).mark(widgets::Mark::Radio(i == app.session.pattern));
                let item = widgets::menu_row(ui, row, Sense::click_and_drag());
                app.register_in(ui, &format!("pattern.picker.{i}"), item.rect);
                ui.painter().rect_filled(Rect::from_center_size(item.rect.right_center() - vec2(10.0, 0.0), vec2(8.0, 8.0)), 2.0, t::rgb_of(pattern.color));
                if item.clicked() {
                    act = Some(("pattern.select", json!({"pattern": i})));
                    ui.close();
                }
                if item.secondary_clicked() {
                    asked = Some(i);
                }
                if item.dragged() || item.drag_stopped() {
                    (dragged, dropped) = (Some(i), item.drag_stopped());
                }
                lines.push(item.rect);
            }
            ui.clip_rect()
        });
        // A dragged line lands in the place of the one it is let go over: a bar shows where. Only
        // over the lines in sight: lines scrolled away sit under the finds and past the list's end.
        let Some((from, at)) = dragged.zip(ui.input(|i| i.pointer.interact_pos())).filter(|(_, at)| view.contains(*at)) else { return };
        let to = lines.iter().position(|line| at.y < line.bottom()).unwrap_or(lines.len().saturating_sub(1));
        if let Some(line) = lines.get(to).filter(|_| to != from) {
            ui.painter().with_clip_rect(view).hline(line.x_range(), if to > from { line.bottom() } else { line.top() }, Stroke::new(2.0, t::ACCENT()));
            if dropped {
                act = Some(("pattern.move", json!({"pattern": from, "to": to})));
            }
        }
    });

    // The list closes on the click that asks for a line's menu: the menu is the button's, opened
    // where the pointer is, for the line that is remembered.
    let ctx = button.ctx.clone();
    let open = asked.map(|i| {
        ctx.data_mut(|d| d.insert_temp(menu, i));
        egui::SetOpenCommand::Bool(true)
    });
    let line = ctx.data(|d| d.get_temp::<usize>(menu)).and_then(|i| Some((i, project.patterns.get(i)?)));
    let mut rename = None;
    egui::Popup::context_menu(button).id(menu).open_memory(open).show(|ui| {
        let Some((i, pattern)) = line else { return ui.close() };
        let last = project.patterns.len().saturating_sub(1);
        ui.label(egui::RichText::new(&pattern.name).color(t::TEXT_DIM()).small());
        if widgets::menu_item(app, ui, MENU, "rename", "Rename…", true) {
            rename = Some((i, pattern.name.as_str()));
        }
        if let Some(color) = widgets::color_menu(app, ui, MENU, pattern.color, "The pattern's colour, in the list and on its playlist clips") {
            act = Some(("pattern.set", json!({"pattern": i, "color": color})));
        }
        ui.separator();
        for (label, command) in ITEMS {
            let possible = match command {
                "pattern.moveUp" => i > 0,
                "pattern.moveDown" | "pattern.merge" => i < last,
                _ => true,
            };
            if widgets::menu_item(app, ui, MENU, &widgets::menu_id(label), label, possible) {
                act = Some((command, json!({"pattern": i})));
            }
        }
    });
    if let Some((i, name)) = rename {
        app.ask("Rename pattern", name, "pattern.set", json!({"pattern": i}));
    }
    if let Some((command, params)) = act {
        app.exec(command, params);
    }
    // As by their keys: Find next empty asks for the name.
    if let Some(command) = find {
        app.invoke(command);
    }
}
