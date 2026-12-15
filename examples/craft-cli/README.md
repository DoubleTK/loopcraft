# loopcraft-cli scripting examples

- `two_sections.jsonl`: a hand-written JSON-lines script (`{"id","params"}` per line).
  `loopcraft-cli script two_sections.jsonl --bounce out.wav` (48 kHz; `.ogg`, `.flac`, `.mp3` work too).
- `boot_intro.tempo.json`: what `cue_sheet.py tempo` writes for a cue sheet.
  `loopcraft-cli score --from-tempo boot_intro.tempo.json --emit score.jsonl --bounce intro.wav --save intro.loopproj`
  builds one pattern and marker per shot, on that shot's bars. Edit `score.jsonl` and re-run it with `script`.

Ticks are 96 per quarter note: a 4/4 bar is 384 ticks. The drums are a Drum Machine, which plays
a piece per key: 60 kick, 61 snare, 62 closed hat, 63 open hat, 70 cymbal.

`score` refuses a cue sheet it cannot follow exactly: a shot without a whole number of bars (1 or
more), a `beats_per_bar` outside 1–32, a bpm outside 10–522, more than 1024 bars in all,
or a score of more commands than a script holds (10,000, or 1 MiB: some 800 bars of 4/4).
