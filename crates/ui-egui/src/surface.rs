//! Tools ▸ Control creator: the user's own control surface. Knobs, sliders and buttons are added
//! from the strip along the top, laid out in a grid in the order they were added, and each one's
//! right-click menu links it to the last tweaked parameter, unlinks, renames, changes its kind or
//! removes it. What the surface holds is the project's (`loopcraft_engine::surface`); every change
//! goes through a command.

use egui::accesskit::Role;
use egui::{Align2, Rect, Sense, Ui, pos2, vec2};
use loopcraft_engine::surface::{kind_name, level, linked_name, steps};
use loopcraft_project::{ControlKind, SurfaceControl};
use serde_json::json;

use crate::LoopcraftApp;
use crate::focus;
use crate::theme::{self as t, font};
use crate::widgets::{self, LINE};

const PAD: f32 = 12.0;
/// Controls in a row, and the room each takes.
const COLUMNS: usize = 5;
const CELL: egui::Vec2 = vec2(96.0, 120.0);
/// Where the controls themselves sit in a cell, above its two lines of lettering.
const FACE: f32 = 72.0;

pub fn show(app: &mut LoopcraftApp, ctx: &egui::Context, workspace: Rect, frame: egui::Frame) {
    if !app.session.view.control_creator {
        return;
    }
    let at = workspace.min + vec2(120.0, 90.0);
    app.session.view.control_creator = widgets::window(app, ctx, egui::Id::unique("surface"), "Control creator", at, workspace, frame, body);
}

fn body(app: &mut LoopcraftApp, ui: &mut Ui) {
    let controls = app.session.project.surface.clone();
    let rows = controls.len().div_ceil(COLUMNS).max(1);
    let size = vec2(COLUMNS as f32 * CELL.x + 2.0 * (PAD + 8.0), LINE + 8.0 + rows as f32 * CELL.y + 2.0 * (PAD + 8.0));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, egui::CornerRadius { nw: 0, ne: 0, sw: 4, se: 4 }, t::RACK());
    let panel = rect.shrink(PAD);
    widgets::sunken(p, panel, 4.0, t::INSET());
    let area = panel.shrink(8.0);
    let (strip, grid) = area.split_top_bottom_at_y(area.top() + LINE);

    // The strip: a button for each kind of control.
    let mut x = strip.left();
    for (kind, id, caption, hint) in [
        ("knob", "surface.addKnob", "Add knob", "Add a knob to the surface: it sweeps the parameter it is linked to"),
        ("slider", "surface.addSlider", "Add slider", "Add a slider to the surface: it sweeps the parameter it is linked to"),
        ("button", "surface.addButton", "Add button", "Add a button to the surface: it switches the parameter it is linked to off and on"),
    ] {
        let button = Rect::from_min_size(pos2(x, strip.top()), vec2(84.0, LINE));
        if widgets::text_button(app, ui, id, button, caption, false, hint) {
            app.exec("surface.add", json!({"kind": kind}));
        }
        x = button.right() + 6.0;
    }

    let grid = grid.with_min_y(grid.top() + 8.0);
    if controls.is_empty() {
        let line = "Add a control, then right-click it to link it to the last parameter you tweaked";
        widgets::label(ui.painter(), Rect::from_min_size(grid.min, vec2(grid.width(), LINE)), line, 12.0, t::TEXT_DIM());
        return;
    }
    for (n, control) in controls.iter().enumerate() {
        let (column, row) = ((n % COLUMNS) as f32, (n / COLUMNS) as f32);
        let cell = Rect::from_min_size(grid.min + vec2(column * CELL.x, row * CELL.y), CELL).shrink(4.0);
        cell_ui(app, ui, n, control, cell);
    }
}

/// One control: its face, what it is called and what it moves, and its right-click menu.
fn cell_ui(app: &mut LoopcraftApp, ui: &mut Ui, n: usize, control: &SurfaceControl, cell: Rect) {
    let id = format!("surface.{n}");
    let (face, text) = cell.split_top_bottom_at_y(cell.top() + FACE);
    let linked = linked_name(&app.session, control);
    let at = level(&app.session, control);
    let hint = match &linked {
        Some(target) => format!("{}: moves {target}. Right-click to link, rename or remove", control.name),
        None => format!("{}: linked to nothing. Tweak a parameter, then right-click this and link it", control.name),
    };
    let resp = match control.kind {
        ControlKind::Knob => {
            let rect = Rect::from_center_size(face.center(), vec2(48.0, 48.0));
            // While it is dragged the knob goes from where the drag has taken it, not from where its
            // parameter landed: a parameter of choices rounds every move, and a drag made of moves
            // smaller than half a choice would otherwise never get to the next one.
            let (held, widget) = (egui::Id::unique(&id).with("held"), egui::Id::unique(&id));
            let dragged = ui.ctx().is_being_dragged(widget);
            if !dragged {
                ui.ctx().data_mut(|d| d.remove::<(u64, f32)>(held));
            }
            let from = ui.ctx().data(|d| d.get_temp::<(u64, f32)>(held)).filter(|(gesture, _)| dragged && *gesture == app.gesture).map_or(at, |(_, v)| v);
            let moved = widgets::knob(app, ui, &id, rect, from, at, &hint);
            let resp = ui.ctx().read_response(widget);
            // A key goes a choice at a time on a parameter of choices.
            let keyed = resp.as_ref().and_then(|resp| app.focus.nudge(ui, resp)).map(|nudge| nudged(nudge, at, steps(&app.session, control)));
            if let Some(to) = keyed.or(moved).filter(|_| linked.is_some()) {
                // A drag is one undo step; each key is a step of its own.
                let mut params = json!({"control": n, "value": to});
                if keyed.is_none() && resp.as_ref().is_some_and(egui::Response::dragged) {
                    ui.ctx().data_mut(|d| d.insert_temp(held, (app.gesture, to)));
                    params["drag"] = json!(app.drag_key(&id));
                }
                app.exec("surface.move", params);
            }
            resp
        }
        ControlKind::Slider => Some(slider(app, ui, n, Rect::from_center_size(face.center(), vec2(24.0, face.height() - 8.0)), at, linked.is_some(), &hint)),
        ControlKind::Button => {
            let rect = Rect::from_center_size(face.center(), vec2(64.0, 30.0));
            let on = at >= 0.5;
            let resp = widgets::hit(app, ui, &id, rect, Sense::click(), &hint);
            widgets::button_face(ui.painter(), rect, &resp, t::RACK_BUTTON(), on);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, if on { "On" } else { "Off" }, font(12.0), if on { t::TEXT_DARK() } else { t::TEXT() });
            widgets::access(app, ui, resp.id, |node| {
                node.set_role(Role::Switch);
                node.set_toggled(on.into());
            });
            if resp.clicked() && linked.is_some() {
                app.exec("surface.move", json!({"control": n, "value": if on { 0.0 } else { 1.0 }}));
            }
            Some(resp)
        }
    };

    let (name, target) = text.split_top_bottom_at_fraction(0.5);
    let p = ui.painter();
    p.with_clip_rect(name).text(name.center(), Align2::CENTER_CENTER, &control.name, font(12.0), t::TEXT());
    let (moves, color) = linked.map_or(("Not linked".to_string(), t::TEXT_DIM()), |target| (target, t::ACCENT()));
    p.with_clip_rect(target).text(target.center(), Align2::CENTER_CENTER, moves, font(10.0), color);

    if let Some(resp) = resp {
        if matches!(control.kind, ControlKind::Knob | ControlKind::Slider) {
            widgets::access(app, ui, resp.id, |node| {
                if let Some(intervals) = steps(&app.session, control) {
                    // Slider values are percentages. One increment moves to the next choice.
                    node.set_numeric_value_step(100.0 / intervals as f64);
                }
            });
        }
        menu(app, &resp, n, control);
    }
}

/// The slider of control `n`, standing up: the bottom of its slot is the bottom of the parameter's range.
fn slider(app: &mut LoopcraftApp, ui: &Ui, n: usize, rect: Rect, at: f32, linked: bool, hint: &str) -> egui::Response {
    let id = format!("surface.{n}");
    let resp = widgets::hit(app, ui, &id, rect, Sense::click_and_drag(), hint);
    let p = ui.painter();
    let travel = rect.shrink2(vec2(0.0, 6.0));
    widgets::sunken(p, Rect::from_center_size(rect.center(), vec2(4.0, travel.height())), 2.0, t::INSET_DARK());
    let y = travel.bottom() - travel.height() * at.clamp(0.0, 1.0);
    p.line_segment([pos2(rect.center().x, travel.bottom()), pos2(rect.center().x, y)], t::line(if linked { t::ACCENT() } else { t::TEXT_DIM() }));
    let cap = Rect::from_center_size(pos2(rect.center().x, y), vec2(rect.width() - 4.0, 10.0));
    widgets::raised(p, cap, 2.0, widgets::tint(t::FADER_CAP(), 0.3 * widgets::hover(p, &resp)), false);
    widgets::access(app, ui, resp.id, |node| focus::slider(node, at, None));
    let new = if let Some(nudge) = app.focus.nudge(ui, &resp) {
        Some(nudged(nudge, at, app.session.project.surface.get(n).and_then(|control| steps(&app.session, control))))
    } else {
        resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()).map(|ptr| (travel.bottom() - ptr.y) / travel.height().max(1.0))
    };
    if let Some(to) = new.filter(|_| linked) {
        // A drag is one undo step; each click in the slot, and each key, is a step of its own.
        let mut params = json!({"control": n, "value": to.clamp(0.0, 1.0)});
        if resp.dragged() {
            params["drag"] = json!(app.drag_key(&id));
        }
        app.exec("surface.move", params);
    }
    resp
}

/// Where a key (or assistive technology) puts a control that stands at `at`: on a parameter of
/// `steps` choices an arrow goes to the next choice that way, where its small step would round back
/// to the one it is on.
fn nudged(nudge: focus::Nudge, at: f32, steps: Option<usize>) -> f32 {
    let to = nudge.of(at, at);
    match (nudge, steps) {
        (focus::Nudge::By(_), Some(steps)) if to != at => (at + (to - at).signum() / steps as f32).clamp(0.0, 1.0),
        _ => to,
    }
}

/// The right-click menu of control `n`.
fn menu(app: &mut LoopcraftApp, resp: &egui::Response, n: usize, control: &SurfaceControl) {
    let menu = format!("surface.{n}.menu");
    let tweaked = app.session.controllers.last_tweaked.as_ref().map(|tweak| tweak.label.clone());
    let mut picked: Option<(&str, serde_json::Value)> = None;
    let mut rename = false;
    resp.context_menu(|ui| {
        let link = tweaked.as_ref().map_or_else(|| "Link to last tweaked parameter".to_string(), |label| format!("Link to {label}"));
        if widgets::menu_item(app, ui, &menu, "link", &link, tweaked.is_some()) {
            picked = Some(("surface.link", json!({"control": n})));
        }
        if widgets::menu_item(app, ui, &menu, "unlink", "Unlink", control.target.is_some()) {
            picked = Some(("surface.unlink", json!({"control": n})));
        }
        ui.separator();
        rename = widgets::menu_item(app, ui, &menu, "rename", "Rename…", true);
        for (kind, item) in [("knob", ControlKind::Knob), ("slider", ControlKind::Slider), ("button", ControlKind::Button)] {
            let label = format!("Make it a {}", kind_name(item).to_lowercase());
            if widgets::menu_item(app, ui, &menu, kind, &label, control.kind != item) {
                picked = Some(("surface.set", json!({"control": n, "kind": kind})));
            }
        }
        ui.separator();
        if widgets::menu_item(app, ui, &menu, "remove", "Remove", true) {
            picked = Some(("surface.remove", json!({"control": n})));
        }
    });
    if rename {
        app.ask("Rename control", &control.name, "surface.set", json!({"control": n}));
    }
    if let Some((command, params)) = picked {
        app.exec(command, params);
    }
}

#[cfg(test)]
mod tests {
    use loopcraft_engine::Session;
    use loopcraft_project::{PluginKind, Target, drum};

    use super::*;

    type Harness<'a> = egui_kittest::Harness<'a, LoopcraftApp>;

    fn place(h: &Harness<'_>, id: &str) -> Rect {
        h.state().widgets.iter().rev().find(|(w, _)| w == id).unwrap_or_else(|| panic!("no control '{id}' on screen")).1
    }

    /// A click that is whole within one frame: the harness's frames are long, and a slow press is no click.
    fn click_at(h: &mut Harness<'_>, at: egui::Pos2, button: egui::PointerButton) {
        h.event(egui::Event::PointerMoved(at));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE });
        }
        h.run_steps(3);
    }

    fn click(h: &mut Harness<'_>, id: &str, button: egui::PointerButton) {
        let at = place(h, id).center();
        click_at(h, at, button);
    }

    /// The app with the Control creator open.
    fn window() -> Harness<'static> {
        let mut session = Session::default();
        session.view.browser = false;
        let mut h = Harness::builder().with_size(vec2(1400.0, 860.0)).build_eframe(|_| LoopcraftApp::new(session));
        h.run_steps(3);
        h.state_mut().invoke("tools.controlCreator");
        h.run_steps(3);
        h
    }

    #[test]
    fn controls_are_built_linked_and_moved_in_the_window() {
        let mut h = window();

        // Added from the strip, one of each kind.
        for id in ["surface.addKnob", "surface.addSlider", "surface.addButton"] {
            click(&mut h, id, egui::PointerButton::Primary);
        }
        let kinds: Vec<_> = h.state().session.project.surface.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [ControlKind::Knob, ControlKind::Slider, ControlKind::Button]);

        // Unlinked, a slider moves nothing and says nothing went wrong.
        click(&mut h, "surface.1", egui::PointerButton::Primary);
        assert!(h.state().status.is_empty(), "{}", h.state().status);

        // Its menu links it to the last tweaked parameter; a click in its slot moves that.
        h.state_mut().exec("mixer.set", json!({"insert": 4, "volume": 0.2}));
        h.run_steps(2);
        click(&mut h, "surface.1", egui::PointerButton::Secondary);
        click(&mut h, "surface.1.menu.link", egui::PointerButton::Primary);
        assert_eq!(h.state().session.project.surface[1].target, Some(Target::InsertVolume { insert: 4 }));
        let slot = place(&h, "surface.1");
        click_at(&mut h, slot.center_top() + vec2(0.0, 2.0), egui::PointerButton::Primary);
        let first = h.state().session.project.mixer[4].volume;
        assert!(first > 1.0, "near the top of the slot: above unity");
        // Each click is an undo step of its own.
        click_at(&mut h, slot.center(), egui::PointerButton::Primary);
        assert!(h.state().session.project.mixer[4].volume < first);
        h.state_mut().exec("edit.undo", json!({}));
        assert_eq!(h.state().session.project.mixer[4].volume, first, "undo goes back to the first click");

        // A button links to an effect's switch flicked in the mixer, and switches it.
        h.state_mut().exec("mixer.select", json!({"insert": 1}));
        h.state_mut().exec("mixer.addEffect", json!({"insert": 1, "kind": "reverb"}));
        h.state_mut().plugin_windows.clear();
        h.run_steps(3);
        click(&mut h, "mixer.slot0.enabled", egui::PointerButton::Primary);
        let fx = |h: &Harness<'_>| h.state().session.project.mixer[1].effects[0].enabled;
        assert!(!fx(&h), "the mixer's switch put it off");
        click(&mut h, "surface.2", egui::PointerButton::Secondary);
        click(&mut h, "surface.2.menu.link", egui::PointerButton::Primary);
        assert_eq!(h.state().session.project.surface[2].target, Some(Target::EffectEnabled { insert: 1, slot: 0 }));
        click(&mut h, "surface.2", egui::PointerButton::Primary);
        assert!(fx(&h));
        click(&mut h, "surface.2", egui::PointerButton::Primary);
        assert!(!fx(&h));

        // Removed from its menu.
        click(&mut h, "surface.0", egui::PointerButton::Secondary);
        click(&mut h, "surface.0.menu.remove", egui::PointerButton::Primary);
        assert_eq!(h.state().session.project.surface.len(), 2);
    }

    #[test]
    fn keys_step_a_knob_and_a_slider_through_choices_one_undo_step_a_press() {
        let mut h = window();
        let kind = |channel| json!({"type": "channel-param", "channel": channel, "param": drum::KIND});
        h.state_mut().exec("surface.add", json!({"target": kind(1)}));
        h.state_mut().exec("surface.add", json!({"kind": "slider", "target": kind(4)}));
        h.state_mut().exec("surface.add", json!({"target": {"type": "channel-volume", "channel": 3}}));
        h.run_steps(3);
        let press = |h: &mut Harness<'_>, id: &str, key: egui::Key, times: usize| {
            // The control takes the keyboard, as Tab brings it there.
            h.ctx.memory_mut(|m| m.request_focus(egui::Id::unique(id)));
            h.run_steps(2);
            for _ in 0..times {
                h.key_press(key);
                h.run_steps(2);
            }
        };
        let choice = |h: &Harness<'_>, at: usize| h.state().session.project.channels[at].plugin.get(drum::KIND);

        // A press is a choice: the knob goes from Kick up two, the slider from Snare (the fourth row) down one.
        let snare = choice(&h, 3);
        press(&mut h, "surface.0", egui::Key::ArrowUp, 2);
        assert_eq!(choice(&h, 0), 2.0);
        press(&mut h, "surface.1", egui::Key::ArrowDown, 1);
        assert_eq!(choice(&h, 3), snare - 1.0);

        // On a parameter that goes smoothly, each press is an undo step of its own.
        let volume = |h: &Harness<'_>| h.state().session.project.channels[2].volume;
        let was = volume(&h);
        press(&mut h, "surface.2", egui::Key::ArrowUp, 1);
        let first = volume(&h);
        press(&mut h, "surface.2", egui::Key::ArrowUp, 1);
        assert!(volume(&h) > first && first > was, "{was} {first} {}", volume(&h));
        h.state_mut().exec("edit.undo", json!({}));
        assert_eq!(volume(&h), first, "undo goes back to the first press");
    }

    #[test]
    fn assistive_technology_is_told_a_choice_is_the_step_and_takes_it() {
        use egui::accesskit::{Action, ActionRequest};
        use egui_kittest::kittest::{NodeT, Queryable};

        let mut rig = crate::rig::Rig::with(Session::default(), 1.0 / 60.0);
        rig.run("tools.controlCreator", json!({}));
        rig.run("mixer.addEffect", json!({"insert": 1, "kind": "reverb"}));
        let kind = json!({"type": "channel-param", "channel": 1, "param": drum::KIND});
        rig.run("surface.add", json!({"name": "Choice knob", "target": kind}));
        rig.run("surface.add", json!({"kind": "slider", "name": "Switch slider", "target": {"type": "effect-enabled", "insert": 1, "slot": 0}}));
        rig.run("surface.add", json!({"name": "Smooth knob", "target": {"type": "channel-volume", "channel": 3}}));
        rig.frames(4);
        let choices = steps(&rig.app().session, &rig.app().session.project.surface[0]).unwrap_or_default();
        assert!(choices > 1, "the drum's kind is a choice of {choices}");
        let step = |rig: &crate::rig::Rig, name: &str| rig.h.get_by_role_and_label(Role::Slider, name).accesskit_node().numeric_value_step();

        // A choice of the parameter is the step, an effect's switch the whole travel; a smooth one keeps the small step.
        assert_eq!(step(&rig, "Choice knob"), Some(100.0 / choices as f64));
        assert_eq!(step(&rig, "Switch slider"), Some(100.0));
        assert!(step(&rig, "Smooth knob").is_some_and(|small| small < 100.0 / choices as f64));

        // And the step it is told is the one it makes.
        let act = |rig: &mut crate::rig::Rig, name: &str, action: Action| {
            let (target_node, target_tree) = rig.h.get_by_role_and_label(Role::Slider, name).accesskit_node().locate();
            rig.h.event(egui::Event::AccessKitActionRequest(ActionRequest { action, target_node, target_tree, data: None }));
            rig.frames(3);
        };
        act(&mut rig, "Choice knob", Action::Increment);
        assert_eq!(rig.app().session.project.channels[0].plugin.get(drum::KIND), 1.0);
        assert!(rig.app().session.project.mixer[1].effects[0].enabled);
        act(&mut rig, "Switch slider", Action::Decrement);
        assert!(!rig.app().session.project.mixer[1].effects[0].enabled);
    }

    #[test]
    fn a_slow_drag_steps_a_knob_through_a_parameter_of_choices() {
        let mut h = window();
        h.state_mut().exec("surface.add", json!({"target": {"type": "channel-param", "channel": 1, "param": drum::KIND}}));
        h.run_steps(3);
        let kind = |h: &Harness<'_>| h.state().session.project.channels[0].plugin.get(drum::KIND);
        assert_eq!(kind(&h), 0.0);
        // Moves far smaller than half a choice each, the length of the knob's travel in all.
        let mut at = place(&h, "surface.0").center();
        h.event(egui::Event::PointerMoved(at));
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
        h.run_steps(1);
        for _ in 0..50 {
            at.y -= 3.0;
            h.event(egui::Event::PointerMoved(at));
            h.run_steps(1);
        }
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
        h.run_steps(2);
        assert_eq!(kind(&h), PluginKind::DrumSynth.params()[drum::KIND].max, "the knob went the whole way round");
        assert_eq!(h.state().session.history().0.len(), 2, "adding it, and the one drag");
    }
}
