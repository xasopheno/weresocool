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

## Ops

| op | keys (all optional) | defaults |
|---|---|---|
| `Delay { … }` | `time` (in `l` units), `feedback`, `mix`, `damp`, `cross` | `1/4, 1/2, 1/3, 1/2, 0` |
| `Reverb { … }` | `size`, `damp`, `mix` | `1/2, 1/2, 1/4` |
| `Reverb m` | old spelling, same as `Reverb { mix: m }` | |
| `Filter { … }` | `cutoff` (ratio of `f`), `res` (0..1), `drive`, `mode: Lowpass\|Bandpass\|Highpass` | `4, 1/2, 1, Lowpass` |
| `Drive { … }` | `gain`, `out`, `shape: Tanh\|Fold\|Clip` | `2, 1/2, Tanh` |
| `Ring { … }` | `fm` (modulator as a ratio of `f`), `depth` (0..1) | `3/2, 1` |
| `Comb { … }` | `fm` (resonance as a ratio of `f`), `feedback` (0..0.995), `damp`, `mix` | `1, 9/10, 1/2, 1/2` |
| `Crush { … }` | `bits` (1..16), `rate` (sample-hold rate as a ratio of `f`; 0 = off), `mix` | `8, 0, 1` |
| `Grain { … }` | `size` (in `l`), `density` (grains per `l`), `pitch` (−1 = backwards), `spray` (in `l`), `freeze` (0/1), `mix` | `1/8, 8, 1, 0, 0, 1/2` |
| `Limit { … }` | `gain`, `ceiling` (fraction of full scale), `release` (in `l`), `lookahead` (in `l`) | `1, 49/50, 1/16, 1/64` |

The per-voice filters `Lowpass c q`, `Highpass c q` and `Bandpass c q` take
their cutoff the same way `Filter` does: **as a ratio of the header's `f`, not
in Hz**. At `f: 165`, `Lowpass 8` is 1320 Hz and `Lowpass 1400` is 231 kHz. It
is the header's `f` that scales it, not the note's, so these do not track pitch.
A cutoff past Nyquist is clamped rather than allowed to go unstable.

The core ops `Fm`, `Fa`, `Gm` and `Pa` take an `Lfo { … }` in place of a
number, which is how a note's own parameters vary in time; see below. One op
rides the VOICE rather than the bus:

| op | keys | defaults |
|---|---|---|
| `At { … }` | `x` (right), `y` (up), `z` (forward), `room` (send), each modulatable | `0, 0, 1, 0` |

And one that is neither, because there is only ever one of it:

| op | keys | defaults |
|---|---|---|
| `Room { … }` | `size`, `damp` | `3/4, 1/2` |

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
0.98 so a runaway line decays instead of growing.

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
on. A bus effect has no note, so its parameters read the piece clock only.

`Mod { on: Fm, rate: 1/4, depth: 1/16 }` is the old spelling of
`Fm Lfo { base: 1, rate: 1/4, depth: 1/16 }`. It still parses to exactly that
op, and a test asserts the two render bit-for-bit alike. Nothing prints it.

## At: a place in the room

```
thing | At { x: 1/2, y: 0, z: 2 }
```

The listener is at the origin, `x` to the right, `y` up, `z` forward, and the
distance `r = sqrt(x² + y² + z²)` has `r = 1` as the reference where nothing is
changed. Every key is optional: `x` and `y` default to 0 and `z` to 1, which is
dead ahead at the reference distance.

`Pa` tilts a level between two channels. `At` drives the cues a head actually
uses, which are three unrelated mechanisms and not one knob:

- **Left and right** is an interaural time difference, up to about 660
  microseconds, plus a head shadow that takes level and treble off the far ear.
  The time difference is what turns a pan position into a direction.
- **Up and down** is a notch the outer ear cuts somewhere between 6 and 11 kHz,
  whose centre climbs as a source rises. There is no time or level cue for
  height at all — every point on a cone around the ear axis shares both.
- **Near and far** is a `1/r` level law and an air-absorption lowpass.

Every coordinate takes `~ Lfo`, and that is the point. A position that moves is
far easier to place than one that stands still, and two LFOs a quarter cycle
apart trace a circle around the head:

```
At { x: Lfo { rate: 1/4, depth: 1 },
     z: Lfo { rate: 1/4, depth: 1, phase: 1/4 } }
```

Different rate ratios give different figures, `Tri` gives straight edges and
corners, `Sh` teleports between points, `Walk` drifts. Moving the source also
bends its pitch as the delay changes, which is not an artefact — it is what
happens to a passing car.

Unlike `Mod`, `At` does **not** concatenate: a point is in one place, so the
outer `At` replaces the inner, the rule `osc_type` follows.

**Headphones.** All of this is binaural. On speakers each ear hears both
channels and it collapses to a slightly odd stereo mix.

Three honest limits:

- **Front and back are not separable.** `z: 2` and `z: -2` share a cone of
  confusion, and telling them apart needs an individualised ear model or head
  tracking. Motion resolves it; a static rear placement will not read.
- **Height is personal.** The notch is a function of the shape of your ear.
  Some listeners get it strongly and some not at all.
- **Simultaneous sources fuse.** Expect three to five concurrent positions
  before a constellation stops being a shape and becomes a texture.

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

So `At` has a `room` send, and `Room` declares the one space it feeds:

```
thing | Room { size: 3/4, damp: 1/2 } | At { z: 8, room: 1/2 }
```

The send is fed with the distance law taken back OUT, so its level does not fall
with distance and the ratio falls as `1/r` on its own. Measured on a note at
`z: 1` against the same note at `z: 8`, the direct-to-reverberant ratio tips by
a factor of 3.3, and the test requires at least 3.

**It is one room, however many voices send to it, on however many chains.** A
send bus is the opposite of a per-writer instance: the per-voice part is a
scalar on the way in and costs nothing. Fourteen voices at fourteen distances is
one tank, not fourteen. `Room` follows the same rule `At` does — there is one,
so the outer one wins.

Where the wet comes back is the longest chain suffix every feeder agrees on,
which is what "the master bus" means in a language where a master insert is just
an effect every op happens to carry. Write `| Limit` on `main` and the room
returns through it, so a piece cannot clip past its own ceiling by adding a
send. Feeders that share nothing downstream return the room to master.

`room: 0` (the default) sends nothing, and a `room` with no `Room` declared is
not a quiet room but a no-op, asserted as byte equality.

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

The LFO reads the piece clock (the absolute sample position), so a render
prints the same modulation offline, live, and at any buffer size. An LFO on
a delay `time` is a chorus/flanger.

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
Per-voice parameter modulation (an LFO on a `Lowpass` cutoff) and
audio-rate cross-modulation between named voices are the next milestones.
