# The control surface

A piece can put values on knobs. The knobs are declared in the source, the
render reads them live, and a host draws them:

    weresocool ui piece.socool

opens the piece with a timeline and its knobs. `knobs.socool` is a small
piece with its knobs on the surface, to start from. The same panels are plain
`egui` (`ui/`), so kintaro can draw them next to its player.

## Writing a knob

A knob is a number with a `^` on it, written where the number is:

```
pad = {
  Saw
  | Gm ^1 { max: 3, name: "pad" }
  | Lowpass { cutoff: Lfo { base: ^8 { max: 40 }, rate: ^1/4, depth: ^6 }, q: ^2 }
  | Delay Ctl { time: 3/16, feedback: 1/2, mix: 1/3 }
}
```

`^r` goes anywhere a value goes: a point slot (`Fm Fa Gm Pa Xa Ya Za Ry`), a
filter's or bus stage's argument, the `base`, `rate`, `depth` or `phase` of
an `Lfo { }`. The number is what the knob reads until turned. A trailing
`{ min, max, step, style, scale, name, group }` is optional; `style` is `Slider`
(default), `Knob` or `Toggle`; `scale` is `Log` or `Linear`. `Ctl` before a block — `Delay Ctl { … }`,
`Lowpass Ctl { … }`, `Lfo Ctl { … }` — puts a `^` on every number in it.

A range can be written with the number, in the language's own range word:

```
Fm ^0..1..4        low, here, high: reads 1, moves from 0 to 4
Fm ^0.0..1.0       low, high: rests at the low end
size = ^0.4..0.6..0.8
```

Written in whole numbers it moves by whole numbers; with a decimal or a
ratio anywhere, smoothly. The `^` is what says a value can be moved: a
range without one is a range (`Xa 0..1` in a draw), not a knob.

`group: "body"` says which panel the knob is drawn in. Without it a knob is
drawn with its def, and a named value in a panel of its own; with it, knobs
that belong together sit together, in the order they are written.

Unwritten ranges come from the slot (`Gm` 0..4, `Fm` 1/4..4, a cutoff
1..100 × `f`, a mix 0..1, …), widened to hold the number.

**A knob travels in the ear's measure.** Pitch, frequency, time, gain,
rate, Q and drive are heard as ratios, so their knobs are `Log`: equal
travel is an equal ratio, and the middle of a cutoff from 1 to 100 is 10,
not 50 — on a straight slider the whole of 1..8 was the bottom seven
percent of the throw. A `Log` range that starts at 0 (a `Gm`, a depth) is
an exponential taper over 60 dB, as an audio pot is wound, and still
reaches zero. Pan, mix, phase, damping and the drum macros (already
positions in their drum's space) are `Linear`. A named value knows nothing
of its quantity, so it is `Linear` unless it says `scale: Log`. The knob's group
is its def; its id and label are the written `name`, or
`def.Op[.key][.rate]` with an index when the def has that op more than
once. The formatter prints every knob as `^r`.

### Values

Every number position is a **value**: a number, a knob, a named value, or
`+ - * /` over them (`/` by a number). A value def names one:

```
speed  = ^2 { max: 4 }          -- one slider, "speed"
bright = 8 + 30 * speed         -- derived, no slider
thing  = { Saw | Fm speed | Lowpass { cutoff: bright, q: 1 + speed / 2 } }
```

A named knob is one slider however many places use it: that is a macro.
`wreck = ^0 { max: 1 }` and `Drive { gain: 1 + 8 * wreck }` next to `Grain
{ freeze: wreck }` is one knob from clean to wrecked. A value is defined
before it is used. `speed = 2` is a named number with no slider; put a `^`
on it later.

Under the hood a value is a constant plus a polynomial in knobs, each term
zero at the knobs' written numbers — the same ring the Lfo terms live in,
so `speed * speed` and `Lfo { rate: speed / 4 }` need no new law.

**Beyond the ring.** A `Fn` shape may name a value: `Fn \`step(1 - density,
sh(k)) - 1\`` reads `density`'s knob live, and `sh(k)` is a seeded level
held per cycle, so that is a gate whose odds are a knob. Anything the ring
cannot say — a threshold, `1/(1+k)`, a root — goes through `Fn`.

**Cells.** `[1, 9/8, 5/4]` in a number position is a value that steps:
each time the op is played again it takes the next element and wraps. "Each
time" is the visit — the `Repeat` iteration, which child of a `Seq` or
`Overlay` this is, which step of an `Accum` — innermost wins. `Fm [nine] |
Repeat 7` is seven from nine; `Fm p | Lm [five] | Repeat 30` cycles the
lengths against the pitches; `Overlay [Fm c, Fm c, Fm c]` is the cell `c` as
a chord. A cell written BEFORE a `Seq`, `Overlay` or `Accum` in a pipe
steps with its children: `x | Lm [2, 1] | Seq [a, b, c]` is `x | Seq [Lm 2 |
a, Lm 1 | b, Lm 2 | c]` — the op with the cell, and every op between it and
the `Seq`, is applied inside, per child, in the order written. (`Repeat`
already binds what is before it, so `Fm [nine] | Repeat 7` is unchanged.)
Outside any visit a cell is its first element. Cells are values:
`c = [1, 3/2, 2]`, `2 * c`, `[1, ^2, Rc(1, 2)]`. On a slot, an element may
carry ops after a `|`: `Fm [1, 3/2, 2 | Gm 1/4, Rc(4, 5/4) | phrase | Lm 2]`
— the number is the slot's value, the rest rides that note, and the rest
is any pipe. That is sugar for `Cycle [Fm 1, Fm 3/2, Fm 2 | Gm 1/4, …]`,
and `Cycle [ … ]` is `Choose` by the visit: whole ops as elements, `Cycle
[Fm 1, Fm 3/2, Choose [Fm 2, Fm 4]]` when one step is a roll among notes.

**Randomness.** `Rr(lo..hi)` and `Rc(a, b, c)` are values that draw when the
piece is normalized: fresh per visit, like `Choose`, pinned by `rand_seed`
and by where they are written. `Gm Rc(1, 1/2, 0) | Repeat 16` rolls sixteen
times; `k = Rc(1, 2)` then `Fm k | Gm k` agree within a visit. The ends of
a range are values: `Rr(^-1..^1)` puts a knob on each, so how far the draw
can go each way is turned live — the roll is where between the ends, and
`lo + (hi − lo) × roll` is a value like any other. Live
randomness is the `Sh`/`Walk` shapes and `sh()` in a `Fn`, whose knobs scale
it; a reload re-rolls the rest. A `Fn` that names a cell or a draw reads
that visit's element or roll.

**Names.** A value may be defined below its use, and a function may take
one: `phrase(c) = { Fm c | Repeat 7 }` called as `phrase([1, 9/8, 5/4])`
or `phrase(motif)`. A parameter is bound for the body and gone after.

**`Accum`.** `Accum [a, b, c]` is `Seq [a, a | b, a | b | c]`; `Accum n
[ … ]` takes n steps, cycling the list. Like `Seq` it distributes over what
is before it: `body | Accum 8 [Fm 9/8]` applies the body once and walks the
pitch. Each step is a visit, so `Accum 7 [Fm [9/8, 10/9, 16/15]]` walks up
a scale and `Accum 16 [Fm Rc(9/8, 8/9)]` is a random walk whose step `j` is
one roll, however many later steps compound it.

**Numbers that cannot vary in time** — `Lm Pm Xm Ym Zm Silence`, `AD`, drum
macros, a shape's points, the `O[ … ]` tuples — take any value: a name,
arithmetic, a cell, a draw (`Lm [1, 1/2]`, `Silence Rc(1, 2)`). A knob on
one is **structural**: the number stays what was written, and turning the
knob does not reach the table — letting go writes the number into the file,
which reloads with a crossfade, like a save. `rand_seed: ^19 { max: 99 }` in
the header is the seed on a knob. Structural controls are marked ⟳ in the
surface.

Not yet: a knob on a *bus* stage's Lfo `rate`, `depth` or `phase` (put it on
the argument). A knob
in an imported file cannot be saved from the importing file.

## A knob is a wave

The value becomes a term on the slot's polynomial, exactly like an Lfo term:
the constant stays the written `init`, and one term worth `table − init` is
added. At init the term is zero, so promotion changes nothing until someone
turns the knob — a print with a `^` on a number is byte-identical to one
without — and the ring's own laws say what a knob means in composition: a
knob on the `2` of `Gm 2 | Gm 1/2` is `1 + (t − 2)/2 = t/2`.

An Lfo's `depth` knob makes the depth the knob itself; a `rate` or `phase`
knob moves the wave's own rate or phase. Waves are stateless — a render is
the same across a seek — so turning a rate knob shifts the phase. That is the
price of the determinism contract, and for a control surface it is fine.

The voice reads the knob on its 32-sample control grid and draws straight
between grid points, a free de-zipper. A bus stage reads it per sample
through its 3 ms slew. A knob on a delay `time` sizes the line for the
knob's `max`, not its init.

## Determinism

The knob table (`ParamTable`) is one per process, lock-free. An offline
render — `print`, stems, the snapshot suite — seeds every slot from its
written `init` before rendering, so a print is what the source says
whatever a live session left in the table. A live render reads the table.
"Save to source" writes the turned knobs into the file at the bytes they
came from, and only then is the live state reproducible.

A reload keeps a knob's live value when the same control (by id) is still
there with the same init; a changed literal wins over a turned knob.

One caveat, from instance sharing (`effects.md`): an effect instance is
identified by its written parameters, and a knob is one. Two identical
`Reverb { … }` blocks share one instance; put a knob on one of them and
they are two. Both are linear, so nothing audible changes — but two tails
cross the −100 dBFS floor a little earlier than their sum did, so the print's
last second of near-silence can differ. A knob on an effect nothing else
shares prints byte-identical.

## Save to source

Each control remembers its def and its offset within the def's `name = {`.
The text the grammar parses is not the file (imports resolved, visual
blocks stripped), so file offsets cannot be trusted; the def's header can
be found in the file, and the literal must still read what it did when the
surface was built, whole, or the save is refused and says why. Values are
written as ratios (`3/2`), or as a short decimal when no ratio with a small
denominator is close.

## Tuning a drum

A drum's numbers are read at parse, so a knob on one is structural, like
`Lm ^2`: turning it writes the number back into the file on release and
the piece reloads. `Ctl` on a drum block puts one on every number in it:

```
snare = { Snare 909 Ctl { attack: 1/2, wires: 3/5, tone: 1/2, length: 1/2 } }
kick  = { Kick 808 { tune: ^1 } }
```

Each is named for its def, its drum and its key, `snare.Snare.wires`,
and ranges over what the key means: the macros `attack`, `body`, `tone`,
`length`, `wires`, `metal`, `spread`, `density` from 0 to 1, `tune` from
1/4 to 4.

The macros are not structural. A drum resolves them once at each note's
start, so turning one is heard on the next hit with nothing reparsed and
the piece never restarting — you can ride a drum's tone while the groove
plays. Everything under them (`tune`, `pitch_decay`, `ks_mix` and the
rest) is read at parse and still rewrites the source on release. ⌘S
writes both. Every drum in `lib/drums` is written this way with its
preset's own values, so a kit is a starting point: turn until it is the
drum you want, and the file has it.

## The host

`weresocool ui piece.socool [--buffer 1024] [--lookahead 2]`

- A drum's macro written as something that moves (`tone: ^1/2 + ^1/4 *
  strong`, `length: ^1/3 + ^1/5 * Rr(-1..1)`) says so on its row, and a
  bright line on its slider jumps to each hit as it sounds. So does a
  point slot written the same way (`Gm ^3/2 + ^1/4 * Rr(^-1..^1)`): one
  `Gm` row, not four. What moves it is folded away behind a `+` on the
  row. Opened: one small knob per
  moving term — the knob that scales it, its **amount**, bipolar, so
  below zero it pulls the other way — labelled `× draw`, `× drift`, `×
  strong` in the language's own word — and beside it every other knob
  in the moving term (`draw from`, `draw to` for a draw's ends) and the
  knobs of a named mover (`drift rate`, `drift depth`), the same knobs as
  in that value's own group, shown again where they are heard; then a lane
  of the last four seconds, one bar per hit, up for more and down for less
  than the knob, in the knob's own travel. Which are open is remembered
  per piece. Every `^` is live; a plain number is a number.
- Transport, a scrub track with loop handles (click to seek, drag the
  handles to loop), and one collapsible group per def with a row per knob.
  The piece loops.
- Space, Home, L, ⌘S. Knob values reach the ear in block × lookahead
  samples — 43 ms at the defaults, against a second at the CLI's. The
  underrun count in the transport turns red when the render falls behind;
  `--buffer 2048` if it does.
- A save, or any edit to the file, reloads the piece and carries on from
  where the playhead was; turned knobs keep their values.
- `M`/`S` on a group fade it live through its `#tag` if the def carries
  one, else through its `Gm` knob.
- Saved beside the piece: `<piece>.socool.ui.json` — window, folded groups,
  loop, volume.

## For a host

`weresocool_core::manager::prepare_live` returns the voices, the `Surface`
and the length; `RenderManager::adopt_surface` seeds or remaps
the table (call it before `push_render` / `swap_current_render`);
`weresocool_ast::control::write_back` saves. `weresocool_ui` draws from a
`UiState` and returns `UiAction`s to apply — no engine dependency, and
multi-pass safe. Unit tests that touch the table use slots at or above
`TEST_SLOT_BASE` (200).

## What the surface shows

A piece's surface is what the piece uses. An `import` brings a whole
file's knobs with it, including the library's own audition `main`, and
none of that is yours unless you reach it: a knob is drawn only when
`main` can get to the def that wrote it, transitively, and through the
import's own defs: a piece that plays `drill.boom` shows `drill.kick`,
which only drill's text names. An unused import costs nothing on the
panel. The knob still exists, still holds its
written number and still seeds a print; it is only not shown.

## Mute and solo

Every def that `main` reaches is a group in the panel, and its header has
an M and an S. A mute silences every voice that carries a point from
that def; a solo silences every voice that carries none of the soloed
ones. Nothing has to be written for it — the points remember the defs
they came through — though a `#tag` is matched the same way, and a
group whose def has a `Gm` knob is muted through that knob instead. A
voice is muted whole: if one voice plays `Seq [a, b]`, muting `a` takes
`b` with it. A voice under several defs (`bell | echo`) is decided by all
of them at once: muted if any is muted, heard under a solo if any is
soloed. So soloing `bell` keeps its echo, and muting `echo` takes out
what came through it.

## Switching a stage off

An effect's off is its `mix: 0`: the language already says so, and the
surface makes it a switch. A row whose knob is a stage's `mix` (`Delay`,
`Reverb`, `Crush`, `Comb`, `Grain`, `Resonator`) has a `⏻` by its name;
off, the table reads zero there and the stage is dry while the knob keeps
its value and the row dims. A group with such stages has a `⏻` in its
header that throws them all. Nothing is written and nothing reloads, and
the stage keeps hearing its input while off, so an echo switched back on
mid-phrase answers what already played. A `Filter`, a `Drive`, a `Limit`
have no `mix` and no dry to fall back to, so no switch. Muting a group is
a different thing: it silences every voice that came through the def,
which for an effect def is every voice it colours.

## Meters

Every group's header carries a level bar, and the transport carries the
master's: the loudest sample since the last frame, falling at 36 dB a
second, with a mark that holds the peak for a moment. The last dB before
the top is red. A group's level is the peak of every voice that carries a
point from its def, however it was mixed. Hover a bar for the numbers.

## Live input

```
weresocool ui sax.socool --mic --buffer 256
```

`--mic` opens the default input. What comes in is tracked, and the piece
reads the tracking as three values, on slots past every knob:

| | is | written |
|---|---|---|
| `Mic.f` | the pitch heard, as a ratio of the header's `f` | 1 |
| `Mic.g` | the level: an RMS envelope, 2 ms up and 80 ms down, near 1 for a moderate instrument | 1 |
| `Mic.on` | 1 while a pitch is heard above the gate, else 0 | 0 |

They are values like any other: `Fm Mic.f` plays what is played, `Fm 3/2 *
Mic.f` a fifth above it, `Gm Mic.g` breathes with it, `Filter { cutoff: 2 +
6 * Mic.g }` opens with it. `Mic.f` and `Mic.g` are written 1, so a point
on them is not a rest, and a print reads the mic at its written numbers
like every other knob: in a print someone holds `f` at a level of 1 with
the gate open, so a mic piece prints as the piece on one note. `Mic.f` holds the last pitch through a breath, so a
voice on it does not fall to nothing between notes; `Mic.g` does, and
`Mic.on` holds through the gaps in a phrase so a voice following the mic
has no holes in it.

What the mic gives is continuous: a pitch, a level and a gate, each of
them a value that moves while you play. It does not give note starts.
Telling one tongued note from the next is onset detection, which the
tracker does not do, so there is no way to write "strike a bell on every
note I play". A bell on the mic is a bell that follows: blown rather
than struck, bending where you bend.

`Lag t` displaces what a point hears. `horn | Fm 3/2 | Lag 1` is the
horn a fifth up, hearing the mic one `l` behind: it plays what you
played a beat ago, at the breath you had then. A canon at the fifth at
the distance of a beat. Everything the point reads lags that much: the
mic, every knob, every wave on the piece clock. Its own note clock is its
own, so its envelope and its exciter do not. `Lag` is the lag operator of
time series, `L y(t) = y(t − 1)`, and composes as it does there: `Lag 1
| Lag 2` is `Lag 3`. It is not an echo: a lagged voice is a note in its own
sound, still shaped by everything written on it, and it costs a ring of
what the table held rather than a delay line of audio. It reaches back
five and a half seconds at 48 kHz. Where the language displaces a point
in time with `Seq [Silence t, …]`, `Lag t` displaces the world the point
hears; both are ops, and they compose.

The tracker is McLeod's normalized square difference over an FFT
autocorrelation, with the first peak within 7% of the highest taken as
the period, so a strong second harmonic is not the octave and a missing
fundamental is still the fundamental; the peak is interpolated to a
fraction of a cent. It looks between 70 and 1600 Hz. A short window (two
and a half periods of a tenor saxophone's low Bb, 21 ms) is read first
and a long one (36 ms, down to 70 Hz) only when the short one is unclear,
so a note is found about four 256-sample blocks after it starts. A block
costs 25 µs. With `--mic` the render happens in the audio callback, so
the round trip is the input block, the tracking, and the output block:
about 30 ms at a block of 256, and the smaller the block the shorter.
The gate is set against the room, not against a number. The tracker
keeps the quietest level it has heard lately, which is your room, and
opens a margin above it; the margin only moves while nothing pitched is
being heard, so a held note cannot drag it up behind itself. Two sliders
in the transport set it and are remembered per piece: `gate` moves that
margin, left hearing more of the room and right less, and `mic` is how
loud what it hears reads as `Mic.g`. `Mic.g` is measured *over* the room
and is zero while the gate is shut, so a piece on it goes properly
silent when you stop rather than droning on the room. The release is slow,
so the gate holds through the gaps in a phrase rather than chattering,
which is what a follower wants and what makes it useless as an onset.

One frame's pitch is one guess, and a single bad guess is an octave you
hear. Four rules keep the line honest: a median of the last five frames
in cents, so a stray frame is outvoted rather than averaged in; a limit
of a whole tone on what one frame can move the pitch; an octave guard,
so a reading near twice or half the held pitch keeps the held octave;
and a higher clarity bar to start a note than to hold one. A move larger
than the limit is taken as soon as two frames agree, which is about ten
milliseconds, so a slur still lands. These are the cheap approximation
of what pYIN does with a hidden Markov model over several candidates per
frame, which is where to go if this is still not steady enough.

With `--mic` the transport shows what the tracker hears: a dot for the
gate, the nearest note and the cents from it, a bar for the level. The
latency it shows is a block in, the tracker's half window and a block
out. Turn the numbers in the tracker (`analyze/src/pitch.rs`) against
this readout and your own horn.

The DAW's monitor (`kintaro`) is the same thing written for it: the armed
sound with `Fm Mic.f | Gm Mic.g`.
