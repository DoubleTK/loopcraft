# Mixer

What you can do here: set the level and pan of each mixer track, route tracks into one another,
send part of a track to another, key a compressor from another track, and load up to 25 effects on
each track.

Open it with <kbd>F9</kbd>.

![The mixer in its compact layout: the master and seven named tracks, with the Lead track selected and its effect rack at the right](images/mixer.png)

## Strips

The first strip is the master (**M**). The others are insert tracks; a new project has twenty. A
channel plays into the track whose number is in its row in the [channel rack](channel-rack.md).

From top to bottom of a strip:

| Control | What it does |
|---|---|
| Number and name | Click to select the track and see its effects. <kbd>Ctrl</kbd>+click (or <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+click) to add a track to the selection or take it out, <kbd>Shift</kbd>+click to select every track from the selected one to this one; a plain click selects one track again, and so does moving, adding or deleting a mixer track, or an undo or redo. Double-click to rename it. Right-click for the track menu |
| Light | Mute. Right-click to solo. <kbd>Ctrl</kbd>+click to solo this track alone. <kbd>Alt</kbd>+click (or <kbd>Alt</kbd>+<kbd>S</kbd> for the selected track) to solo it with every track routed into or out of it, so a bus keeps its sources and its way to the master; do it again to end the solo |
| Upper knob | Pan |
| Lower knob | Stereo width. Turn it clockwise to narrow toward 0% (mono) and counterclockwise to widen toward 200%. Hold <kbd>Shift</kbd> for fine adjustment. Hover to read the value or double-click to reset to 100% |
| Readout | The highest peak since the last reset, in dB. It turns red once the track has gone over 0 dB. Click to reset |
| Fader and meter | Level. Drag; hold <kbd>Alt</kbd> for fine steps; double-click for 0 dB. With several tracks selected, the fader of any of them sets them all to the same level, as one undo step. Right-click for **Create automation clip**, **Link to controller…** and **Reset this track** |
| Small knob and light at the foot | Routing from the selected track: see below |

The master stays in view while the other strips scroll with the bar underneath. In a short mixer
pane, use **Stereo width** in the track menu when the lower knob is hidden.

## Routing, sends and sidechain

Select a track. The controls at the foot of the other strips now say where it goes, and cables along
the bottom draw its routes.

- The light at the foot of the **master** strip: the selected track's route to the master. Click to
  switch it off or on.
- The knob at the foot of **another track**: a send from the selected track to that track. Drag it up
  to make the send and set its level; drag it down to zero to remove it.
- Right-click that knob for:
  - **Route to this track only**: the selected track stops feeding the master and plays into this
    track instead (a group bus).
  - **Send to this track**: an ordinary send.
  - **Sidechain to this track**: the send is not heard; it keys the Compressor or Noise Gate on
    that track when their **Detector** is set to sidechain.

Tracks stay in time with each other whatever is on them: when an effect delays its track (a
[Maximizer that looks ahead](effects.md#look-ahead)), the mixer delays the other tracks, sends and
sidechain keys by as much.

To duck one track under another without a compressor, put a
[Peak Controller](effects.md#peak-controller) on the loud one and link it to the other's fader.

## Effects

The rack at the right belongs to the selected track and starts with ten slots. Once they fill, a
new empty slot appears under the last effect, up to 25. When the slots run past the foot of the
mixer, scroll the rack with the wheel or the bar at its right.

![The list of effects that opens from an empty slot, with a search field at its top](images/mixer-add-effect.png)

- Click an **empty slot** for the list of effects. Type in the search field to narrow it, then click
  one: it lands in the slot and its window opens. **Paste** at the top puts the copied effect there.
- Click a **loaded slot** to open the effect's window. Drag it up or down to reorder.
- The **light** at its left switches the effect off and on.
- The **knob** at its right is the mix: how much of the signal goes through the effect.
- Right-click a loaded slot:

  ![The right-click menu of an effect slot](images/mixer-effect-menu.png)

  | Item | What it does |
  |---|---|
  | Replace with | Swaps the effect; the slot keeps its mix and switches |
  | Presets | The effect's factory presets, [your own](instruments.md#your-own-presets), and **Save preset…** |
  | Move up, Move down | |
  | Bypass / Switch on | |
  | Smart disable | When on, the effect stops working while it has nothing to process |
  | Copy, Paste over, Delete | |

Effects run from the top slot down. They are described in [Effects](effects.md). You can also drag
an effect from the [browser](browser.md) onto a strip.

## The track menu

Right-click a strip's name: **Rename…**, **Color…**, **Route *channel* here** (the channel selected
in the rack), **Copy state to** (name, colour, level, pan, polarity, width and effects to another
track; routing stays), **Reverse polarity**, **Stereo width**, **Move left**, **Move right**,
**Solo with its routing** (as <kbd>Alt</kbd>+click on the light), **Add track after**, **Save state…** and **Load state…** (a `.loopmix` file), **Reset**,
**Delete track**.

**Reverse polarity** flips both channels after the track's level and pan controls. If two aligned
recordings of the same signal have opposite polarity, reversing one makes them add together. If the
recordings are identical, aligned and at equal levels, reversing one makes them cancel to silence.
A tick shows that polarity is reversed. The project saves this setting. Choose it again to turn it off.

**Stereo width** narrows or widens the track's stereo image before its level and pan: **Mono** sends
the same signal to both sides, **100%** leaves it as it comes, and **150%** and **200%** raise the
difference between the sides. A signal that is already the same on both sides stays as it is. The
project saves the width, and `mixer.set` takes any width from 0 to 2.

Deleting a track sends its channels to the master and removes the sends to it, its automation clips
and its controller links. Moving a track keeps everything that points at it pointing at it. An
automation clip or a controller that drives a send stays with that send when other sends are added
or removed around it.

## Layouts

The button above the effect rack switches the strips between **Compact**, **Wide**, and **Large**
with taller meters. **+** beside it adds a track after the selected one.

![The mixer floated and in its wide layout](images/mixer-wide.png)

## From the keyboard

<kbd>←</kbd> and <kbd>→</kbd> go from a control to the same control of the strip beside it, and
the mixer scrolls along; <kbd>↑</kbd> and <kbd>↓</kbd> go along a strip, except on the pan knob,
stereo width knob, fader and send knob, which they turn (<kbd>Tab</kbd> steps off those). See
[Keyboard and screen readers](interface.md#keyboard-and-screen-readers).

## Known limits

- Only the Compressor and the Noise Gate listen to a sidechain; the [Vocoder](effects.md#voice) takes its
  carrier from one.
- Levels and meters were checked by setting them and reading them back, not by ear.
