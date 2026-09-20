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
`{ min, max, step, style, name }` is optional; `style` is `Slider`
(default), `Knob` or `Toggle`. `Ctl` before a block — `Delay Ctl { … }`,
`Lowpass Ctl { … }`, `Lfo Ctl { … }` — puts a `^` on every number in it.

Unwritten ranges come from the slot (`Gm` 0..4, `Fm` 1/4..4, a cutoff
1..100 × `f`, a mix 0..1, …), widened to hold the number. The knob's group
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
a chord. Outside any visit a cell is its first element. Cells are values:
`c = [1, 3/2, 2]`, `2 * c`, `[1, ^2, Rc(1, 2)]`. On a slot, an element may
carry ops after a `|`: `Fm [1, 3/2, 2 | Gm 1/4, Rc(4, 5/4) | phrase | Lm 2]`
— the number is the slot's value, the rest rides that note, and the rest
is any pipe. That is sugar for `Cycle [Fm 1, Fm 3/2, Fm 2 | Gm 1/4, …]`,
and `Cycle [ … ]` is `Choose` by the visit: whole ops as elements, `Cycle
[Fm 1, Fm 3/2, Choose [Fm 2, Fm 4]]` when one step is a roll among notes.

**Randomness.** `Rr(lo..hi)` and `Rc(a, b, c)` are values that draw when the
piece is normalized: fresh per visit, like `Choose`, pinned by `rand_seed`
and by where they are written. `Gm Rc(1, 1/2, 0) | Repeat 16` rolls sixteen
times; `k = Rc(1, 2)` then `Fm k | Gm k` agree within a visit. Live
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

## The host

`weresocool ui piece.socool [--buffer 1024] [--lookahead 2]`

- Transport, a scrub track with loop handles (click to seek, drag the
  handles to loop), and one collapsible group per def with a row per knob.
  The piece loops.
- Space, Home, L, ⌘S. Knob values reach the ear in block × lookahead
  samples — 43 ms at the defaults, against a second at the CLI's. The
  underrun count in the transport turns red when the render falls behind;
  `--buffer 2048` if it does.
- A save, or any edit to the file, reloads the piece from the top, as
  `weresocool watch` does; turned knobs keep their values.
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

## Mute and solo

Every def that `main` reaches is a group in the panel, and its header has
an M and an S. A mute silences every voice that carries a point from
that def; a solo silences every voice that carries none of the soloed
ones. Nothing has to be written for it — the points remember the defs
they came through — though a `#tag` is matched the same way, and a
group whose def has a `Gm` knob is muted through that knob instead. A
voice is muted whole: if one voice plays `Seq [a, b]`, muting `a` takes
`b` with it.

## Meters

Every group's header carries a level bar, and the transport carries the
master's: the loudest sample since the last frame, falling at 36 dB a
second, with a mark that holds the peak for a moment. The last dB before
the top is red. A group's level is the peak of every voice that carries a
point from its def, however it was mixed. Hover a bar for the numbers.

## Scenes

A scene is a delta from the piece as written, with a weight that is a
value:

```
Scene b = {
    "loop.Feedback.gain": 6/5,
    "string.Loop.damp": 1/3,
    "bloom": 1/2,
}
```

Every knob a scene names reads `written + Σ weight × (target − written)`.
The weight `b` is a knob of its own, in the `scenes` group, from −1 to 2:
at 0 the piece is as written, at 1 it is the scene, past either end it
goes further than the scene did, or the other way. Two scenes add. And
`b` is a value, so `Fm 1 + b / 4` is legal, and a cell or a draw on it
is too.

The weight is whatever value the name has. Write none and it is a knob.
Write one and it is that:

```
breath = Lfo { rate: 1/32, depth: 1, shape: Tri }
Scene breath = { "bell.Body.decay": 6, "hall.Reverb.shimmer": 3/5 }
```

and the whole scene breathes on its own, no knob. `breath = 1/2` holds
it half way; `breath = ^0 { max: 3 }` is a knob with a bigger reach.

That is the whole mechanism; what it gives:

- a **macro**: save a scene where twelve knobs moved, and its weight turns
  twelve knobs.
- a **morph**: one weight from 0 to 1. Or two.
- a sound that **evolves**: make the weight an `Lfo`.
- **extrapolation**, which no slider between two points has.

The keys are control ids, the ones the panel shows on hover: `def.Op`,
`def.Op.key`, `def.Op[2].key`, a value's name. A structural knob (one
that rewrites the file) cannot be in a scene: a scene is a sound, not an
edit.

`+ scene` at the bottom of the panel writes the surface as it sounds now
— each knob plus what the scenes already weighted in — as a new `Scene`
block at the end of the file, naming only the knobs that differ from the
source. After the reload the new weight sits at 1 and the knobs it
captured are back at their written values, so nothing audible changed;
it now has a name and a knob. Turn the weight down to hear the source,
past 1 to hear more of it, or `Save to source` to bake the knobs.
