# LoopCraft manual

How to make music with LoopCraft, window by window. Every page was written by driving the app and
checking what it did, and each ends with what does not work yet. LoopCraft is early alpha: read the
limits.

## Pages

| Page | What it covers |
|---|---|
| [The interface](interface.md) | Toolbar, hint bar, windows, themes, names in other scripts, settings, keyboard shortcuts, working with the keyboard alone and with a screen reader |
| [Channel rack](channel-rack.md) | Step sequencer, graph editor, channel groups, pattern length, channel settings |
| [Piano roll](piano-roll.md) | Note tools, chord stamps, scales, the Tools menu, the event lane |
| [Playlist](playlist.md) | Clips, tracks, time selection, loop region, markers, audio clips |
| [Mixer](mixer.md) | Strips, routing, sends, sidechain, effect slots |
| [Instruments](instruments.md) | The sixteen built-in instruments and their parameters |
| [Effects](effects.md) | The thirty-three built-in effects and their parameters |
| [Automation](automation.md) | Automation clips, curve shapes, the editor, LFO, controller links |
| [Recording](recording.md) | Typing keyboard, step entry, MIDI, audio input, score log |
| [Audio editor](audio-editor.md) | Cutting, fading, levelling, stretching and repairing a sampler's sample, and processing a folder of files |
| [Browser](browser.md) | Your folders, search, favourites, drag and drop |
| [Files](files.md) | Demo songs, saving, backups, templates, packages, import and export |
| [Performance mode](performance.md) | Launching the playlist's clips live, scenes, quantisation, recording a performance, MIDI pads |
| [Tools](tools.md) | Riff machine, chord progression, pickers, performance monitor, macros |
| [Scripts and macros](scripts.md) | The script language, recording macros, the Script output window, examples |
| [Shortcuts](shortcuts.md) | Every command and its default key |
| [For agents](agents.md) | Driving LoopCraft from a script or an AI agent |
| [Troubleshooting](troubleshooting.md) | No sound, devices, recovery, names shown as boxes, where files live |

## Ten minutes: the demo song

1. Start LoopCraft. The **Welcome** window opens: under **Learn**, click **First Light**. (To open
   the demo at any time, choose **File ▸ Demo songs ▸ First Light**; **Help ▸ Welcome** brings the
   window back.)

   ![The welcome window: where to start, recent projects, and the demo songs and links](images/welcome.png)
2. Press <kbd>Space</kbd>. The song plays; <kbd>Space</kbd> again stops it.
3. The button at the left of the transport reads **PAT** or **SONG**. <kbd>L</kbd> switches between
   playing the selected pattern on a loop and playing the whole playlist.
4. In pattern mode, pick another pattern with the arrows beside the pattern name in the toolbar. The
   channel rack shows the steps of the pattern you picked.
5. Click a few steps in the rack while it plays. <kbd>Ctrl</kbd>+<kbd>Z</kbd> takes each one back.
6. Press <kbd>F7</kbd> for the piano roll, <kbd>F5</kbd> for the playlist, <kbd>F9</kbd> for the mixer,
   <kbd>F6</kbd> for the channel rack.
7. Point at anything: the bar at the top left says what it does.
8. **File ▸ Demo songs** has three more: a house track, a swung lo-fi beat and an ambient piece in
   6/8. [Files](files.md#demo-songs) says what each one shows.

## Ten minutes: a first beat from an empty project

1. **File ▸ New** (<kbd>Ctrl</kbd>+<kbd>N</kbd>), or **New empty project** in the Welcome window. The rack holds four drum channels: Kick, Clap, Hat
   and Snare. (**File ▸ New from template** has other places to start: see
   [Files](files.md#templates).)
2. Click steps 1, 5, 9 and 13 of the Kick row, and steps 5 and 13 of the Clap row. Right-click a
   step to switch it off.
3. Right-click the **Hat** name and choose **Fill each 2 steps**.

   ![The channel rack with a kick on every beat, claps on two and four and hats on every second step](images/first-beat-rack.png)

4. Press <kbd>Space</kbd>. The pattern loops. Drag the tempo display up or down to change the speed.
5. Click **+** under the rows and choose **Triple Osc**. Its window opens; close it, or pick a preset
   from the bar at its top first.
6. Press <kbd>F7</kbd>. The piano roll opens on the new channel. Click in the grid to add notes;
   drag a note to move it, drag its right edge to change its length, right-click to delete it.
7. Press <kbd>F4</kbd> for a second pattern. Type a name for it and press <kbd>Enter</kbd> (or
   <kbd>Escape</kbd> to keep the one it has), then write a variation.
8. Press <kbd>F5</kbd> for the playlist. Click a pattern's name in the list at its left, then click
   the grid to place it. Place a few, one after another.
9. Press <kbd>L</kbd> so the transport reads **SONG**, then <kbd>Space</kbd>: the playlist plays.
10. In the mixer, click a track, then click an empty slot at the right and pick **Reverb**.
11. **File ▸ Save** (<kbd>Ctrl</kbd>+<kbd>S</kbd>), then **File ▸ Export ▸ WAV file…**
    (<kbd>Ctrl</kbd>+<kbd>R</kbd>) to write the song as audio.

Each step is covered in depth on the page for its window.

## Known limits of this manual

- It was written on Windows from scripted runs of the app without a sound card. Everything that
  needs a device (audio takes, MIDI hardware, device settings) is described from what the controls
  and commands do, and marked where it was not heard. Recording notes, the count-in and loop
  recording were checked against a scripted clock, not by ear.
- The parameter and shortcut tables are generated from the app's own tables with
  `cargo xtask manual`, so they are exact for the version they were generated from.
