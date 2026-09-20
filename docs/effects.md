# Effects: the bus, the voice, and the room

Effects are ordinary ops. They ride the pipe like `Fm` or `Lowpass`, they
live in definitions, and definitions import like anything else. What is
different is *where they run*: not inside a voice, but on the mixed audio
after synthesis, in stateful instances whose tails carry across notes.

```
{ f: 311.127, l: 1, g: 1/2, p: 0 }

space = {
  Delay { time: 3/8, feedback: 3/5, mix: 1/3, cross: 1 }
  | Reverb { size: 4/5, mix: 1/4 }
}

main = {
  Overlay [
    melody | space,
    bass | Reverb { size: 4/5, mix: 1/4 },
  ]
}
```

## Waveforms

Beside `Sine`, `Saw`, `Tri`, `Square`, `Noise`:

| op | what |
|---|---|
| `Fn \`sin(tau * x) + sin(3 * tau * x) / 3\`` | a waveform as a function of the phase `x` (0..1); `t` is seconds into the note, `k` is cycles, so a wave can evolve. No value names here; they are for the `Fn` on an `Lfo`. |
| `Table [0, 1, 0, -1]` | one cycle of points, interpolated, the last gliding back to the first |
| `Strike { hard: 1/2 }` | a mallet: one pulse at the note's start, 30 ms of thump at `hard: 0`, 1 ms of noise at `hard: 1`. Silent after, and hot (16 before the header's gain), because a `Body` is unity gain for a sustained sound and a pulse carries little: it is what strikes a `Body`, not something to hear bare. |
| `Bow { pressure: 1/2, velocity: 1/2 }` | stick-slip at the note's pitch: the saw of the string under the hair with `pressure` its grit, `velocity` its level and how fast it speaks. Into a `Body` it is bowed. |
| `FmOsc { ratio: 2, index: 4, feedback: 1/4 }` | two operators and feedback. `ratio` is the modulator's frequency as a multiple of the carrier's; `index` is a slot and takes an `Lfo`, a knob, a cell (`index: Lfo { base: 4, rate: 1, depth: 4, shape: Env [1, 0], clock: Note }` is the brass); `feedback` feeds the carrier its own last sample. |

Naive waveforms alias past a few kHz of harmonics; a `Lowpass` is there.
`Overlay [Table [..] | Gm 1 - m, Table [..] | Gm m]` with a knob `m` is a
wavetable morph, no new op needed.

## Ops

| op | keys (all optional) | defaults |
|---|---|---|
| `Delay { … }` | `time` (in `l` units), `feedback`, `mix`, `damp`, `cross`, `drive` (a saturator in the feedback path; 0 = none, and then `feedback` may pass 1), `shape: Tanh\|Fold\|Clip` | `1/4, 1/2, 1/3, 1/2, 0, 0, Tanh` |
| `Reverb { … }` | `size` (the room 0..1), `damp`, `mix`, `decay` (tail feedback 0..1, 1 forever; unwritten it follows `size`), `predelay` (in `l`; unwritten it follows `size`), `low` (cut the lows out of the tail 0..1), `high` (dull the tail 0..1), `width` (0 mono .. 1), `freeze` (above 1/2 the tank holds), `shimmer` (octave-up feedback 0..1) | `1/2, 1/2, 1/4, –, –, 0, 0, 1, 0, 0` |
| `Reverb m` | old spelling, same as `Reverb { mix: m }` | |
| `Filter { … }` | `cutoff` (ratio of `f`), `res` (0..1, past 1 it rings on its own, and driven, past that it is an oscillator), `drive` (into the saturator in front and the one on the state; 0 = clean), `mode: Lowpass\|Bandpass\|Highpass\|Notch\|Peak\|Lowshelf\|Highshelf\|Ladder`, `gain` (an amplitude ratio for `Peak` and the shelves: 2 is +6 dB), `shape: Tanh\|Fold\|Clip` | `4, 1/2, 1, Lowpass, 1, Tanh` |
| `Drive { … }` | `gain`, `out`, `shape: Tanh\|Fold\|Clip` | `2, 1/2, Tanh` |
| `Ring { … }` | `fm` (modulator as a ratio of `f`), `depth` (0..1) | `3/2, 1` |
| `Comb { … }` | `fm` (resonance as a ratio of `f`), `feedback` (0..0.995; driven, to 1.2), `damp`, `mix`, `drive` (a saturator in the loop; 0 = none), `shape` | `1, 9/10, 1/2, 1/2, 0, Tanh` |
| `Crush { … }` | `bits` (1..16), `rate` (sample-hold rate as a ratio of `f`; 0 = off), `mix` | `8, 0, 1` |
| `Grain { … }` | `size` (in `l`), `density` (grains per `l`), `pitch` (−1 = backwards), `spray` (in `l`), `freeze` (0/1), `mix` | `1/8, 8, 1, 0, 0, 1/2` |
| `Limit { … }` | `gain`, `ceiling` (fraction of full scale), `release` (in `l`), `lookahead` (in `l`) | `1, 49/50, 1/16, 1/64` |
| `Room { … }` | `size`, `damp` — a `Reverb` fed with the distance law undone, fully wet; see *The room* | `3/4, 1/2` |
| `Resonator { … }` | `fm` (the first mode as a ratio of `f`), `modes` (1..32), `decay` (60 dB time of the first mode, in `l`), `bright` (each mode's level against the one below, 0..1), `spread` (mode `k` sits at `k^spread`: 1 harmonic, 1.05 a stiff string, 2 a bar), `mix`, `drive` (into the saturator on the wet: 1 the plain bound, more a gong), `shape`, `ratios: Free\|Bar\|Marimba\|Bell\|Drum` (where the modes sit; `Free` is `k^spread`, a table is stretched by `spread`), `strike` (0..1 along the thing: at 1/2 the even modes are nodes; 0 weights nothing) | `1, 12, 1, 3/4, 1, 1/2, 1, Tanh, Free, 0` |
| `Feedback { … }` | `gain` (loop gain; past 1 the loop takes off), `time` (in `l`; floors at one render block), `damp`, `drive` (into the saturator that bounds the loop; 0 = none, and then `gain` caps below 1), `shape`, `from: "name"` (return a named line instead of this chain's own tail) | `1/2, 1/4, 1/3, 1, Tanh, –` |
| `Loop [ … ] { … }` | a loop around a chain of bus stages, run a sample at a time: `time` (in `l`, one sample at the least) or `fm` (a pitch: one period; wins), `gain` (past 1 it takes off), `damp`, `drive` (into the saturator on the return; 0 = none, and then `gain` caps below 1), `shape`, `mix` (1 = the loop alone) | `–, –, 1/2, 1/3, 1, Tanh, 1` |
| `Send "name"` | copies what reaches it onto a named line and passes it on | |
| `Recv "name"` | a source: the named line, one render block late, with a chain of its own after it (`Recv "sub" \| Lm 8 \| Reverb { … }`) | |

The per-voice filters are blocks like everything else:

```
Saw | Lowpass { cutoff: 8, q: 1 }
Saw | Notch { cutoff: 4, q: 3 } | Peak { cutoff: 8, q: 2, gain: 2 } | Lowshelf { cutoff: 2, gain: 1/2 } | Highshelf { cutoff: 20, gain: 3/2 }
Saw | Lowpass { cutoff: Lfo { base: 4, depth: 20, shape: Env [-1, 1], rate: 1/4, clock: Note }, q: 2 }
```

`cutoff` is **a ratio of the header's `f`, not Hz**, the same way `Filter`'s
is: at `f: 165`, `cutoff: 8` is 1320 Hz. It is the header's `f` that scales
it, not the note's, so these do not track pitch.

`Body` is the one voice block that DOES track the note. It is a modal
bank the note strikes — `Body { fm, modes, decay, bright, spread, mix,
drive, shape, ratios, strike }`, the keys of `Resonator` — whose modes sit at the note's
frequency times `fm` and follow it as a `Portamento` glides. When the note
changes the old bank keeps ringing at the old pitch while a fresh one
takes the new, so one line rings like a marimba, a bar, a bell:

```
Noise | AD(1/128, 1/16, 1) | Fm [1, 9/8, 5/4, 3/2] | Body { modes: 9, decay: 3/2, spread: 3/2 } | Repeat 8
```

`ratios` says what kind of thing: `Free` puts mode `k` at `k^spread`;
`Bar` is a free bar (1, 2.76, 5.40, 8.93 …), `Marimba` a tuned one
(1 : 4 : 10), `Bell` a church bell with its hum at 1/2 and its minor
third at 1.2, `Drum` a membrane; `spread` stretches any table. `strike`
is where along the thing the note lands: at 1/2 the even modes are nodes
and go silent, near an end everything rings, and a cell on it
(`strike: [1/2, 1/5, 1/3]`) moves the mallet.

Feed it clicks and noise; that is what strikes a thing. A sustained sine
on a mode is a bow pressed too hard — the body swells into its saturator
and holds. A rest after a note carries the tail; an op without a `Body`
passes by the tails, which ring on beneath it. `decay` is in `l`; every
key takes an `Lfo` on either clock. The defaults are `1, 12, 1, 3/4, 1,
1/2, 1, Tanh`, and only the keys you write are printed back. `q` defaults to 1. Both take
an `Lfo`, and since a voice filter belongs to the point, every shape and either
clock — a modulated filter is retuned on the 32-sample control grid. A cutoff
past Nyquist is clamped rather than allowed to go unstable. `Lowpass 8 1` is the
old spelling and still parses; the formatter prints the block.

The core ops `Fm`, `Fa`, `Gm` and `Pa` take an `Lfo { … }` in place of a
number, which is how a note's own parameters vary in time; see below. Position
is four more such slots, `Xa` `Ya` `Za` `Ry`, with scales `Xm` `Ym` `Zm`, and
`Binaural` renders them for a head; see *Position*.

`Limit` is a brick wall with lookahead. Nothing leaves above `ceiling`,
and it gets there without the sound a bare clamp makes: the signal is
delayed by `lookahead` while the gain is computed from peaks that have not
arrived, so the gain is already down when the transient lands. Drive it with
`gain`. Channels are linked, so limiting never pulls the image sideways.
`lookahead` is a delay line's length rather than a knob, so it is read once
and an LFO on it does nothing.

`Reverb`'s `size` is the room. Every delay in the plate is stated in seconds
and scaled by it, so a bigger room takes longer to answer as well as longer
to fade, and an LFO on `size` sweeps the walls.

`Comb` is a delay one period long with high feedback: noise in, a tone
out; a click in, a plucked string. `Crush` quantises and sample-holds, both
modulatable, so the aliasing sweeps. `Grain` records what passes through
into a four-second buffer and plays it back as a cloud of windowed grains:
`spray: 0, density: 8, size: 1/8` is a stutter, `pitch: 2` a shimmer,
`pitch: -1` reverse, a big `spray` with high `density` a smear, and a
square LFO on `freeze` a rhythmic hold. Every grain's random choices are a
hash of its index, so the cloud renders the same every time.

`Filter` is a 12 dB/oct state-variable filter with a tanh drive in front;
`res: 1` is on the edge of ringing. `Drive` is a waveshaper on the whole
bus: saturation, a four-stage wavefolder, or a hard clip. `Ring` multiplies
by a sine at `fm × f` Hz: a tremolo below 20 Hz, sum-and-difference metal
above it.

`cross: 1` makes the delay ping-pong; `damp` darkens each repeat / the tail.
Every ratio is clamped to its range at render time; feedback tops out at
0.98 so a runaway line decays instead of growing — unless there is a
`drive` in the loop. Then the saturator is what bounds it, feedback may
pass 1, and the repeats grow into saturation and hold there: a `Comb`
that sustains, a `Delay` that never fades, a `Filter` whose resonance is
an oscillator. `shape` picks the saturator: `Tanh` is warm, `Clip` hard,
and `Fold` in a loop is a harmonic explosion — every lap folds again.

`Filter { mode: Ladder }` is the transistor ladder: four one-poles in a
row with a saturator at every stage and the output fed back to the input.
24 dB/oct, lowpass only, `gain` ignored; `res` past 1 and it sings on its
own. The state-variable modes are cleaner and take every shape; this one
is the sound people mean.

`Resonator` is a modal resonator: a bank of two-pole resonators at the modes
of a string, a bar or a bell, each with its own decay, the higher ones
dying sooner. A click in and it rings like something struck; noise in and
it is bowed. Any voice, drum or effect is the exciter — `Kick doom | Resonator
{ fm: 2, modes: 9, spread: 3/2, decay: 2 }` is a struck bar, `Noise | Gm
1/8 | Resonator { modes: 24, bright: 9/10, decay: 4 }` a string under a bow.
The wet sum passes through a `tanh`, so a sustained tone on a mode swells
and saturates instead of running away.

`Loop [Filter { cutoff: 4, res: 9/10 }, Drive { gain: 3 }] { fm: 1, gain: 1 }`
is the short loop: what comes out of the stages goes back into them
`time` later, or one period of `fm`, a sample at a time. A click in is a
plucked string with whatever the chain does in the string — a filter
darkens it, a fold makes it snarl, a `Ring` in there detunes every lap.
`Loop [] { fm: 1, gain: 49/50 }` is Karplus–Strong; `Loop [Filter { … }]
{ time: 1/64, gain: 6/5, drive: 2 }` is a filter screaming into itself.
The stages inside are ordinary bus stages fed one sample per call, so a
`Reverb` or `Grain` in a loop works and costs what you would expect; a
`Loop` in a `Loop` is allowed. Nothing that makes a note goes in there.

`Send "name"` and `Recv "name"` are the sends. A `Send` copies what
reaches it onto a named line the whole piece can read and passes it on;
a `Recv` is a source — a voice of its own, with `Lm` for its length and
a chain after it — that plays the line back one render block late (a
quarter second in a print at the default settings, the audio buffer in
the ui). `bass = { Saw | Fm 1/2 | Send "sub" }` and `hall = { Recv "sub"
| Lm 16 | Reverb { mix: 1, size: 9/10 } }` is a reverb send; two voices
can `Send` to one name and their sum is on it. `Feedback { from: "sub" }`
returns the named line into its own chain instead of its own tail, so a
loop can run across voices: the bass into the pad's filter, the pad back
into the bass.

`Feedback` closes a loop. Wherever it stands on a chain, what reaches it is
sent back, `time` later, into the start of every chain that ends there:
`x | Filter { .. } | Reverb { .. } | Feedback { gain: 6/5, damp: 1/2 }`
feeds the reverb's tail back into the filter, and past unity gain the
loop takes off and the `tanh` holds it — no-input mixing, on a bus. The
signal itself passes through untouched; the loop is a second path. The
bus runs a block at a time, so the return is read from what earlier
blocks wrote: a `time` shorter than the block floors at it (a quarter
second in a print at the default settings, the audio buffer in the ui),
so a loop is a long loop; the short ones are `Comb` and `Delay`.

An unknown key is a parse error that names the valid keys, and so is a
word where a number belongs (`cutoff: Bandpass`) or the reverse.

The modular reading: `Filter { cutoff: Lfo { base: 6, rate: 1/4, depth: 5, shape: Sh }, res: 17/20, drive: 3 }`
is a resonant filter with a sample-and-hold stepping its cutoff every
quarter note. See `modular.socool` for a whole rack.

## Any argument can vary in time

`Fm`, `Fa`, `Gm` and `Pa` take a number, or a number that varies:

```
Sine | Fm Lfo { base: 1, rate: 1/4, depth: 1/16 }             -- vibrato
Saw  | Gm Lfo { base: 1, rate: 2, depth: 1/2, shape: Tri }     -- tremolo
Saw  | Gm Lfo { base: 1/2, depth: 1/2, rate: 1/4, shape: Env [-1, 1, -1], clock: Note }
                                                                -- a one-shot swell across a 4-second note
Saw  | Fa Lfo { rate: 1/2, depth: 20, shape: Fn `sin(tau * x) * exp(-3 * x)` }
                                                                -- any function of the phase
Saw  | Gm Lfo { base: 1/2, depth: 1/2, rate: 1/2, shape: Steps [1, -1, -1, 1, 1, -1, 1, -1] }
                                                                -- an eight-step gate, one bar per 2 l
Sine | Fm Lfo { base: 1, depth: 1, rate: 1/4, shape: Steps [0, 1/4, 1/2, 1] }
                                                                -- a pitch sequence: f, 5/4 f, 3/2 f, 2 f
pad  | Pa Lfo { rate: 1/8, depth: 1 }                          -- it walks across
```

`base` is the value the op would have had on its own; for `Fa` and `Pa` it
defaults to 0, and a plain `Fm 1` under a wobble is `base: 1`. Depth is in the
op's own units: an `Fm` depth of `1/16` is a sixteenth of `f`, an `Fa` depth of
`55` is 55 Hz, a `Gm` depth of `1/2` swings the gain from half to one and a
half. `Pa` is a tilt between the channels on top of whatever pan the point
carries.

The slot behind the op becomes a polynomial — a constant plus terms, each term
a depth times a product of waves — and it composes exactly. `Fm Lfo{…} | Fm 3`
scales the base and the depth together; `Fm Lfo{…} | Fm Lfo{…}` multiplies the
two, and the cross term is a term whose wave list is both waves, which is what
one wobble modulating another actually is. Nothing is approximated and nothing
is refused. `Pm` and `Lm` stay constants: nobody has asked to wobble a pan
multiplier, and a length cannot vary inside the note it is the length of.

Every wave reads one of two clocks. `clock: Piece`, the default, is the
absolute sample position, so eight notes with eight start times share one
rotation and a render is the same offline, live, at any buffer size and across a
seek. `clock: Note` restarts at the note's first sample, for envelopes:

```
Saw | Lm 4 | Gm Lfo { base: 1, rate: 1/4, depth: -4/5, shape: Saw, clock: Note }
```

is a four-second ring-out that starts at full whichever second the note begins
on. A bus stage's key takes the note clock too: the bus hands every stage
where the voice's note is, so `Grain { pitch: Lfo { …, shape: Env [1, 0],
clock: Note } }` sweeps down from each hit. A chain with a key on the
note clock gets an instance per voice, since each voice's notes are its
own; the rest of the chain is shared as before.

`Mod { on: Fm, rate: 1/4, depth: 1/16 }` is the old spelling of
`Fm Lfo { base: 1, rate: 1/4, depth: 1/16 }`. It still parses to exactly that
op, and a test asserts the two render bit-for-bit alike. Nothing prints it.

## Position: `Xa` `Ya` `Za` `Ry` `Binaural`

Position is three slots on the point, with the offset law pan already had:
`x = xa × xm + basis.x`. `Xa`, `Ya`, `Za` add and take an `Lfo`; `Xm`, `Ym`,
`Zm` scale the offset. The listener is at the origin, `x` to the right, `y` up,
`z` forward, and the header's `x: 0, y: 0, z: 1` is added last, so an unplaced
point sits at the reference distance dead ahead and `Za 1` is one unit further
out — the way `Fa 55` is 55 Hz above `f`. Write `z: 0` in the header to make
`Za` absolute.

```
thing | Xa 1/2 | Za 2 | Binaural
thing | Xa Lfo { rate: 1/4, depth: 1 } | Za Lfo { rate: 1/4, depth: 1, phase: 1/4 } | Binaural
```

The second is a circle: two waves a quarter cycle apart. `Ry` is a turn about
the vertical, in turns, added; `Ry 1/4` takes dead ahead to the right. The
point is evaluated as `R(ry) · (offset ⊙ scale) + basis` in that fixed order,
so `Ry` commutes with `Xa` on the pipe even though rotation and translation do
not in geometry, and a figure of many points turns rigidly under one
`Ry Lfo { … }`. Rotation is about the listener.

`Binaural` renders the position for a head: an interaural delay of up to 660
microseconds, a head shadow that takes level and treble off the far ear, a
pinna notch climbing 6 to 11 kHz with height, and a `1/r` level law with air
absorption. It has to be written, because the reference position is not an
identity — the fractional delay is a lowpass and the notch is a filter — so
running it on every point would change every piece that never asked. And a
point can carry a position for the eye with no ears at all: a placed point's
position rides onto the visualiser's `Op4D`, evaluated per frame, whether or
not it is `Binaural`, and kintaro draws it there relative to the camera.

**Headphones.** All of this is binaural. On speakers each ear hears both
channels and it collapses to a slightly odd stereo mix.

Three honest limits:

- **Front and back are not separable.** `Za 1` and `Za -3` share a cone of
  confusion, and telling them apart needs an individualised ear model or head
  tracking. Motion resolves it; a static rear placement will not read.
- **Height is personal.** The notch is a function of the shape of your ear.
  Some listeners get it strongly and some not at all.
- **Simultaneous sources fuse.** Expect three to five concurrent positions
  before a constellation stops being a shape and becomes a texture.

Localisation runs on onsets and on broadband spectrum, so give it something to
work with. A sine carries almost no positional information: no edges for the
ears to compare and no high end for the notch to cut. Noise, plucks and clicks
place; pure tones do not. `spatial.socool` is the tour.

`At { x, y, z }` is the old spelling and still parses, to `Xa x | Ya y |
Za (z − 1) | Binaural` — its `z` was absolute. Nothing prints it.

### The room

The strongest distance cue is not level. It is the ratio of direct sound to
reverberant: walk away from something in a room and the direct drops as `1/r`
while the reverberant field barely moves, so the balance tips. Level and air
absorption alone make a far sound into a quiet dull near sound, which is not the
same thing at all.

A `Reverb` on the chain cannot give you this, and it is worth understanding why:
a bus effect sits AFTER the voice, so a far voice's reverb is attenuated by
`1/r` exactly as much as its direct sound is. The ratio never moves however far
away you put it. There is a test asserting precisely that.

`Room` is a `Reverb` with one line of difference: its input is the signal with
the distance law taken back OUT, so its level does not fall with distance and
the ratio falls as `1/r` on its own. It is fully wet. A send is a parallel copy
at a gain, and the language already has parallel:

```
hall = { Overlay [Gm 1, Gm 1/2 | Room { size: 3/4, damp: 1/2 }] }
thing | At { z: 8 } | hall
```

The dry arm goes on as usual; the `Room` arm is a stage in pipe order, sharing
one tank with everyone who writes the same parameters and reaches the same
chain after it, like every other stage. The send amount is the `Gm` on the copy
and composes like any gain. A hall is a def. Measured on a note at `z: 1`
against the same note at `z: 8`, the direct-to-reverberant ratio tips by a
factor of 3.3, and the test requires at least 3.

Because it is a stage, its position means what a stage's position means: a
`Limit` written after the room holds the room, one written before it does not.
On a voice that was never placed there is no distance to undo, and a `Room` is
byte-for-byte a fully wet `Reverb`.

Localisation runs on onsets and on broadband spectrum, so give it something to
work with. A sine carries almost no positional information: no edges for the
ears to compare and no high end for the notch to cut. Noise, plucks and clicks
place; pure tones do not. `spatial.socool` is the tour.

## Modulation

Any key takes a number, or a number being wobbled:

```
Delay { time: 1/8 }
Delay { time: Lfo { base: 1/8, rate: 1/4, depth: 1/64, shape: Tri, phase: 1/4 } }
```

`Lfo` is an ordinary `Name { key: value }` block, like every other value in the
language. `base` is the value being wobbled; leave it out and it is 0.

The old spelling `1/8 ~ Lfo { … }` still parses and means the same thing, and
there is a test asserting the two render bit-for-bit alike. Nothing prints it
any more. It went because `~` was the only infix operator in the language
besides the pipe, and because the one thing an `Lfo` block could not say was the
value it was modulating. Writing the base both ways at once is an error rather
than a sum.

- `rate` is in cycles per `l`, so a faster piece wobbles faster with it.
- `depth` is the peak excursion in the key's own units.
- `shape` is `Sine` (default), `Tri`, `Saw`, `Square`, `Sh` or `Walk`. `Sh` is
  sample-and-hold: a new random level every cycle, held. `Walk` glides
  between those levels, a hand drifting on a knob. The levels are a hash
  of the cycle index, so a piece renders the same every time.
- Sidechain pumping needs no module: `Drive { gain: Lfo { base: 1, rate: 1/4, depth: -1/2, shape: Saw } }`.
- `phase` is a starting offset in cycles.

A bus key is the same polynomial a point's slot is: every shape, either
clock, knobs on the Lfo's own rate, depth and phase, products of waves
brought by a value. It reads the piece clock or the note clock, never
the block, so a render prints the same modulation offline, live, and at
any buffer size. An LFO on a delay `time` is a chorus/flanger.

Any of these values — a bare literal, an Lfo's `base`, `rate`, `depth` or
`phase`, a filter's or stage's argument — can also be a **knob** (`Gm ^2`),
a **cell** that steps per visit (`Lm [1, 1/2]`), or a **draw** under the
seed (`Gm Rc(1, 1/2, 0)`). A knob is a wave on the same polynomial, zero until
turned, so it composes with everything here. See `control_surface.md`.

## Instances and sharing

An effect instance is identified by its written parameters **together with the
header's `l` and `f`**, because a `time: 1/4` under `l: 1` and under `l: 2` are
different delays and must not share a line. The practical consequence is that a
watch-mode edit to the header re-parses into fresh instances rather than finding
its tails still ringing; an edit anywhere else keeps them. Two points that reach
the same downstream chain share one instance of every effect on it:

```
Overlay [ a | Delay { time: 1/4 }, b ] | Reverb { size: 3/4 }
```

puts `a` through the delay into the *same* reverb `b` reaches directly, and
`melody | space` twice is one delay fed by both lines — one module, two
cables in. Both effects are linear, so sharing is inaudible; it just keeps
the instance count down and lets a tail survive a watch-mode re-parse.

Chain order is signal order: `| Delay | Reverb` is not `| Reverb | Delay`. A
delay into a reverb puts each repeat in the room; a reverb into a delay repeats
the room itself. Driving a filtered signal makes harmonics the filter never
sees, and filtering a driven one removes them. All asserted.

**Not everything in the pipe is a stage, though.** A bus effect is a stage, and
stages are ordered. `At`, `Room` and `Mod` are declarations: `At` says where a
voice is, `Room` says what room the piece has, and `Mod` rides the voice's own
pitch, gain or place. For those, position in the pipe carries no meaning, and
`a | At { … } | Reverb` and `a | Reverb | At { … }` render identically. Several
`Mod`s accumulate and commute, for the same reason `Fm 2 | Fm 3` is `fm = 6`.

## What this is not

Effects do not touch note envelopes, and a point's own `Lm` does not scale a
delay time (only the piece's `l` does, like a filter cutoff follows `f`).
Audio-rate cross-modulation between named voices is the next milestone.
