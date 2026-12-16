//! The control surface (Tools ▸ Control creator): knobs, sliders and buttons the user adds, names
//! and links to parameters, kept in the project (`surface` in `engine.inspect`).
//!
//! A control drives its parameter as a linked hardware controller does: what it is set to (0–1)
//! lands through [`loopcraft_project::Project::apply_automation`], across the parameter's own
//! range; a button switches between the bottom and the top of it. It links the way a controller
//! does, to a target named as `automation.add` takes one or to the last tweaked parameter. A move
//! of a control counts as a tweak of its parameter (`controllers::target_of`), so the last
//! tweaked parameter, multilink, a Peak Controller that waits and automation recording all follow
//! it. Unlike a hardware controller's, a control's moves are undo steps, one to a gesture (`drag`),
//! as every control on screen makes them.

use loopcraft_project::{ControlKind, MAX_SURFACE, MAX_SURFACE_NAME, SurfaceControl, Target};
use serde_json::{Value, json};

use crate::commands::{Command, cmd, describe, index, missing, need, parse_target, text, toggle};
use crate::controllers::last_tweaked;
use crate::{Error, Result, Session};

const CONTROL: &str = "control (its place on the surface)";

pub const COMMANDS: &[Command] = &[
    cmd("tools.controlCreator", "Control creator", "Tools/Control creator", "", "open? (toggles when omitted)", |s, p| {
        toggle(s, p, |v| &mut v.control_creator)
    }),
    cmd(
        "surface.add",
        "Add surface control",
        "",
        "",
        "kind? (knob|slider|button; a knob when omitted), name? (the parameter's name, or the kind and a number, when omitted), target? (as automation.add takes it; linked to nothing when omitted)",
        add,
    ),
    cmd("surface.set", "Edit surface control", "", "", "control (its place on the surface), name?, kind? (knob|slider|button)", set),
    cmd(
        "surface.link",
        "Link surface control",
        "",
        "",
        "control (its place on the surface), target? (as automation.add takes it; the last tweaked parameter when omitted)",
        link,
    ),
    cmd("surface.unlink", "Unlink surface control", "", "", CONTROL, |s, p| {
        let i = control(s, p)?;
        if let Some(control) = s.edit().surface.get_mut(i) {
            control.target = None;
        }
        Ok(Value::Null)
    }),
    cmd("surface.remove", "Remove surface control", "", "", CONTROL, |s, p| {
        let i = control(s, p)?;
        s.edit().surface.remove(i);
        Ok(Value::Null)
    }),
    cmd(
        "surface.move",
        "Move surface control",
        "",
        "",
        "control (its place on the surface), value (0–1 across the parameter's range; a button is on from 0.5), drag? (the moves of one gesture are one undo step)",
        move_control,
    ),
];

/// What a kind is called, as commands take it and the window shows it.
pub fn kind_name(kind: ControlKind) -> &'static str {
    match kind {
        ControlKind::Knob => "Knob",
        ControlKind::Slider => "Slider",
        ControlKind::Button => "Button",
    }
}

/// What `control` is linked to, by name: the parameter, `(gone)` when the project no longer has
/// it, nothing when it is linked to nothing.
pub fn linked_name(s: &Session, control: &SurfaceControl) -> Option<String> {
    control.target.as_ref().map(|target| crate::controllers::target_name(s, target))
}

/// Where the control stands (0–1): where its parameter stands on its range, the bottom when it is
/// linked to nothing.
pub fn level(s: &Session, control: &SurfaceControl) -> f32 {
    control.target.as_ref().and_then(|target| s.project.automation_level(target)).unwrap_or(0.0)
}

/// How many steps the parameter of `control` takes from the bottom of its range to the top when
/// it is a choice or a switch (an effect slot's on/off is one), so that a key moves it one choice;
/// `None` for a parameter that goes smoothly, or for no parameter at all.
pub fn steps(s: &Session, control: &SurfaceControl) -> Option<usize> {
    let target = control.target.as_ref()?;
    let (kind, param) = match *target {
        Target::ChannelParam { channel, param } => (s.project.channels.iter().find(|c| c.id == channel)?.plugin.kind, param),
        Target::EffectParam { insert, slot, param } => (s.project.mixer.get(insert)?.effects.get(slot)?.plugin.kind, param),
        Target::EffectEnabled { .. } => return Some(1),
        _ => return None,
    };
    if kind.params().get(param)?.choices.is_empty() {
        return None;
    }
    // The range a curve or a control drives, which for some parameters is fewer choices than they have.
    let scale = s.project.automation_scale(target)?;
    Some(((scale.max - scale.min).round() as usize).max(1))
}

/// The place of the control a command names, checked against the surface.
fn control(s: &Session, p: &Value) -> Result<usize> {
    if p.get("control").is_none_or(Value::is_null) {
        return Err(Error::BadParam(format!("'control' is required: the {CONTROL}")));
    }
    let i = index(p, "control", 0)?;
    s.project.surface.get(i).map(|_| i).ok_or_else(|| missing("surface control", i))
}

fn kind(p: &Value) -> Result<Option<ControlKind>> {
    Ok(Some(match text(p, "kind") {
        None if p.get("kind").is_none_or(Value::is_null) => return Ok(None),
        Some("knob") => ControlKind::Knob,
        Some("slider") => ControlKind::Slider,
        Some("button") => ControlKind::Button,
        _ => return Err(Error::BadParam(format!("'kind' {} is not knob, slider or button", p["kind"]))),
    }))
}

fn name(p: &Value, target_label: Option<&str>) -> Option<String> {
    text(p, "name").map(str::trim).filter(|name| !name.is_empty()).or(target_label).map(|name| name.chars().take(MAX_SURFACE_NAME).collect())
}

/// The parameter a command links to, checked against the project, and what it is called. A
/// control does not drive an installed plugin's parameter: its moves are written into the
/// project, which keeps no value for one.
fn target(s: &Session, p: &Value) -> Result<(Target, String)> {
    let target = parse_target(p)?;
    if matches!(target, Target::ChannelPluginParam { .. } | Target::EffectPluginParam { .. }) {
        return Err(Error::BadParam("a control-surface control cannot drive an installed plugin's parameter: use an automation clip".into()));
    }
    let label = describe(s, &target)?.0;
    Ok((target, label))
}

fn add(s: &mut Session, p: &Value) -> Result<Value> {
    if s.project.surface.len() >= MAX_SURFACE {
        return Err(Error::BadParam(format!("the control surface holds at most {MAX_SURFACE} controls")));
    }
    let kind = kind(p)?.unwrap_or_default();
    let target = if p.get("target").is_some_and(|t| !t.is_null()) { Some(target(s, p)?) } else { None };
    let numbered = || format!("{} {}", kind_name(kind), s.project.surface.iter().filter(|c| c.kind == kind).count() + 1);
    let name = name(p, target.as_ref().map(|(_, label)| label.as_str())).unwrap_or_else(numbered);
    let surface = &mut s.edit().surface;
    surface.push(SurfaceControl { kind, name, target: target.map(|t| t.0) });
    Ok(json!({"control": surface.len() - 1}))
}

fn set(s: &mut Session, p: &Value) -> Result<Value> {
    let i = control(s, p)?;
    let (kind, name) = (kind(p)?, name(p, None));
    if let Some(control) = s.edit().surface.get_mut(i) {
        control.kind = kind.unwrap_or(control.kind);
        // A name left empty keeps the one it had.
        if let Some(name) = name {
            control.name = name;
        }
    }
    Ok(Value::Null)
}

fn link(s: &mut Session, p: &Value) -> Result<Value> {
    let i = control(s, p)?;
    let (target, label) = if p.get("target").is_some_and(|t| !t.is_null()) { target(s, p)? } else { target(s, &json!({"target": last_tweaked(s)?}))? };
    if let Some(control) = s.edit().surface.get_mut(i) {
        control.target = Some(target);
    }
    Ok(json!({"control": i, "label": label}))
}

fn move_control(s: &mut Session, p: &Value) -> Result<Value> {
    let i = control(s, p)?;
    let value = need(p, "value")?.clamp(0.0, 1.0) as f32;
    let Some(control) = s.project.surface.get(i) else { return Err(missing("surface control", i)) };
    let value = if control.kind == ControlKind::Button { if value >= 0.5 { 1.0 } else { 0.0 } } else { value };
    let Some(target) = control.target.clone() else {
        return Err(Error::BadParam(format!("surface control {i} ({}) is linked to nothing: link it to a parameter first", control.name)));
    };
    if s.project.automation_scale(&target).is_none() {
        return Err(Error::NotFound(format!("what surface control {i} ({}) moved is no longer in the project", control.name)));
    }
    s.edit().apply_automation(&target, value);
    Ok(json!({"target": target, "level": s.project.automation_level(&target)}))
}

#[cfg(test)]
mod tests {
    use loopcraft_project::{PluginKind, drum};

    use super::*;

    fn run(s: &mut Session, id: &str, p: Value) -> Value {
        s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
    }

    #[test]
    fn controls_are_added_named_linked_and_move_their_parameters() {
        let mut s = Session::default();
        assert_eq!(run(&mut s, "tools.controlCreator", json!({})), json!({"open": true}));
        assert_eq!(s.inspect()["view"]["control_creator"], json!(true));

        // Linked when added: named after the parameter. A knob sweeps it across its own range.
        let kick = json!({"type": "channel-param", "channel": 1, "param": drum::DECAY});
        assert_eq!(run(&mut s, "surface.add", json!({"target": kick})), json!({"control": 0}));
        assert_eq!(s.project.surface[0].name, "Kick Decay");
        run(&mut s, "surface.move", json!({"control": 0, "value": 1.0}));
        assert_eq!(s.project.channels[0].plugin.get(drum::DECAY), PluginKind::DrumSynth.params()[drum::DECAY].max);
        assert_eq!(level(&s, &s.project.surface[0]), 1.0);

        // Linked to nothing, a control is numbered by its kind and moves nothing; then it links to
        // the last tweaked parameter.
        run(&mut s, "surface.add", json!({"kind": "slider"}));
        run(&mut s, "surface.add", json!({"kind": "slider", "name": "  Air  "}));
        let names: Vec<_> = s.project.surface.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Kick Decay", "Slider 1", "Air"]);
        assert!(s.execute("surface.move", &json!({"control": 1, "value": 0.5})).is_err(), "linked to nothing");
        run(&mut s, "mixer.set", json!({"insert": 2, "volume": 0.1}));
        assert_eq!(run(&mut s, "surface.link", json!({"control": 1})), json!({"control": 1, "label": "Insert 2 volume"}));
        run(&mut s, "surface.move", json!({"control": 1, "value": 0.8}));
        assert_eq!(s.project.mixer[2].volume, 1.0, "the fader's law: 0.8 of the travel is unity");

        // A button switches between the ends: an effect on and off.
        run(&mut s, "mixer.addEffect", json!({"insert": 1, "kind": "reverb"}));
        run(&mut s, "surface.add", json!({"kind": "button", "name": "Verb", "target": {"type": "effect-enabled", "insert": 1, "slot": 0}}));
        run(&mut s, "surface.move", json!({"control": 3, "value": 0.2}));
        assert!(!s.project.mixer[1].effects[0].enabled);
        assert_eq!(run(&mut s, "surface.move", json!({"control": 3, "value": 0.7}))["level"], json!(1.0));

        // A move is a tweak: the last tweaked parameter, and with multilink a hardware controller links to it.
        run(&mut s, "options.multilink", json!({}));
        run(&mut s, "surface.move", json!({"control": 0, "value": 0.25}));
        assert_eq!(s.controllers.last_tweaked.as_ref().map(|t| t.label.as_str()), Some("Kick Decay"));
        run(&mut s, "controller.input", json!({"cc": 30, "value": 1.0}));
        assert_eq!(s.project.controllers[0].target, s.project.surface[0].target.clone().unwrap());

        // Renamed, changed in kind, unlinked and removed, each an undo step; a gesture is one.
        run(&mut s, "surface.set", json!({"control": 2, "name": "Shine", "kind": "knob"}));
        run(&mut s, "surface.set", json!({"control": 2, "name": ""}));
        assert_eq!((s.project.surface[2].name.as_str(), s.project.surface[2].kind), ("Shine", ControlKind::Knob));
        let steps = s.history().0.len();
        for value in [0.1, 0.2, 0.3] {
            run(&mut s, "surface.move", json!({"control": 1, "value": value, "drag": "g"}));
        }
        assert_eq!(s.history().0.len(), steps + 1);
        run(&mut s, "surface.unlink", json!({"control": 1}));
        run(&mut s, "surface.remove", json!({"control": 0}));
        assert_eq!(s.project.surface.iter().map(|c| c.target.is_some()).collect::<Vec<_>>(), [false, false, true]);
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(s.project.surface.len(), 4);

        // Bad input is an error and changes nothing.
        let before = s.project.surface.clone();
        for (id, bad) in [
            ("surface.add", json!({"kind": "fader"})),
            ("surface.add", json!({"target": {"type": "channel-volume", "channel": 99}})),
            ("surface.set", json!({"name": "x"})),
            ("surface.set", json!({"control": 9})),
            ("surface.set", json!({"control": -1})),
            ("surface.link", json!({"control": 0, "target": "tempo"})),
            ("surface.move", json!({"control": 0})),
            ("surface.remove", json!({"control": 99})),
        ] {
            assert!(s.execute(id, &bad).is_err(), "{id} {bad}");
        }
        assert_eq!(s.project.surface, before);
    }

    #[test]
    fn a_saved_surface_reloads_with_its_links_and_follows_what_it_links_to() {
        let mut s = Session::default();
        let insert_name = "ö".repeat(MAX_SURFACE_NAME);
        run(&mut s, "mixer.set", json!({"insert": 3, "name": insert_name}));
        run(&mut s, "surface.add", json!({"kind": "slider", "target": {"type": "insert-volume", "insert": 3}}));
        assert_eq!(s.project.surface[0].name, insert_name);
        run(&mut s, "surface.add", json!({"target": {"type": "channel-pan", "channel": 2}}));
        run(&mut s, "surface.add", json!({"kind": "button", "name": "Spare"}));
        let path = std::env::temp_dir().join(format!("loopcraft-surface-{}.loopcraft", std::process::id()));
        run(&mut s, "file.save", json!({"path": path.to_string_lossy()}));

        let mut again = Session::default();
        let opened = run(&mut again, "file.open", json!({"path": path.to_string_lossy()}));
        let _ = std::fs::remove_file(&path);
        assert_eq!(opened["warnings"], json!([]));
        assert_eq!(again.project.surface, s.project.surface);
        assert_eq!(again.inspect()["project"]["surface"][0]["kind"], json!("slider"));
        run(&mut again, "surface.move", json!({"control": 1, "value": 0.0}));
        assert_eq!(again.project.channels[1].pan, -1.0, "the reloaded link still moves its parameter");

        // A mixer track moved: the link follows it. A channel removed: its control stays, linked to nothing.
        run(&mut again, "mixer.moveInsert", json!({"insert": 3, "to": 5}));
        assert_eq!(again.project.surface[0].target, Some(Target::InsertVolume { insert: 5 }));
        run(&mut again, "channel.remove", json!({"channel": 1}));
        assert_eq!((again.project.surface.len(), &again.project.surface[1].target), (3, &None));
    }
}
