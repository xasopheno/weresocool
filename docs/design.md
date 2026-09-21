# The shape of the language

WereSoCool composes with one operator. `a | b` is not function composition. It
is accumulation: every op writes into a slot on the point, and the point is
evaluated once, in a fixed order, after the whole pipe has been read. That is
why `Fm 2 | Fa 10` and `Fa 10 | Fm 2` are the same note, and it is the test
every new op has to pass.

An op belongs in the language if it is one of exactly three things.

## 1. A transform on the point

A slot with a law. There are three laws, and they were all here already.

| law | ops | evaluation |
| --- | --- | --- |
| multiply, against a basis | `Fm` `Gm` `Lm` `Xm` `Ym` `Zm` | `f = basis.f × fm + fa` |
| add, as an offset | `Fa` `Pa` `Xa` `Ya` `Za` `Ry` | `x = xa × xm + basis.x` |
| assign, last one wins | `Sine` `AD` `Binaural` | the outer value |

The two arithmetic laws differ in where the basis goes, and it matters. Pitch
has a reference to multiply against, so `Fm` scales the basis and `Fa` shifts
the result. Position has no reference — the listener is at the origin — so `Xa`
is the offset and `Xm` scales it, exactly as `Pa` and `Pm` always did for pan.
The header's `x: 0, y: 0, z: 1` is added last, a global shift that puts an
unplaced point at the reference distance dead ahead.

Rotation is a slot in turns. `Ry 1/4 | Ry 1/4` is a half turn, and it commutes
with `Xa` on the pipe because the point is evaluated as
`pos = R(ry) · (offset ⊙ scale) + basis` in that fixed order, even though
rotation and translation do not commute in geometry. Rotation is about the
listener. A figure spinning in place at a distance would need a post-rotation
centre, a fourth slot with a known form; it is not built until a piece wants it.

### Any argument can vary in time

Any op that takes a number takes an `Lfo` block instead, and the number is then
the block's `base`:

```
Fm 3/2
Fm Lfo { base: 3/2, rate: 1/4, depth: 1/16 }
Xa Lfo { rate: 1/4, depth: 2 }
```

A slot value is a constant plus a list of terms, each term a depth times a
product of waves. That set is closed under the two arithmetic laws: adding
concatenates terms, multiplying by a constant scales depths, and multiplying
two modulated values distributes, so the cross term is a term whose wave list is
the concatenation of both. `Fm Lfo{…} | Fm Lfo{…}` therefore has an exact
meaning, and it is a musically real one. Nothing is approximated and nothing
is an error.

A gain wave on a written gain of zero — `Gm Lfo { base: 0, depth: 1, shape:
Env [1, 0] }` — is the note's whole gain: no attack, no decay, no ramp from
the note before; the wave, at the point's gain at `Gm 1`, from the first
sample. Such a note is not a rest, and a rest after it carries the wave on.

A wave is any pure function of its clock, and the ring never looks inside
one, so the shape list is open. Six are built in — `Sine` `Tri` `Saw`
`Square` `Sh` `Walk` — and four carry their own data:

```
shape: Env [-1, 1, -1]                 -- one shot: points across one cycle, last point held
shape: Table [0, 1, 1/2, -1]           -- the same, periodic
shape: Steps [1, -1, -1, 1]            -- periodic and held: a step sequencer
shape: Fn `sin(tau * x) * exp(-3 * x)` -- a function of the phase x, seconds t, cycles k
```

A shape carrying its own data needs nothing written around it: in a
slot, `Gm Env [0, 1, 0]` is the wave. One cycle per `l`, the shape's own
numbers as the value, and the clock the shape is for — `Env` is a one
shot so it reads the note's, the rest read the piece's. It is exactly
the `Lfo { rate: 1, depth: 1, shape: …, clock: … }` it stands for and
prints back as itself; write the block when you want another rate, a
depth, a phase or a base. The bare word shapes stay inside the block,
where a word is already what an effect's key takes.

`Env` on the note clock is an envelope, and because a rest continues the
note's clock it stays where it ended — the one-shot `AD` could only
approximate. What a wave may not be is stateful: nothing reads history, so
a render is identical offline, live, at any block size and across a seek.
A bus stage's parameter takes the six built-ins only; the data-carrying
shapes belong to the point's own slots.

Every wave reads one of two clocks. `clock: Piece` is the default and the
absolute sample position: eight notes with eight start times share one
rotation, and a render is identical offline, live, at any block size and across
a seek. `clock: Note` restarts at each note's first sample, for envelopes and
anything else that belongs to the note rather than to the world. Rate is in
cycles per `l` on either clock.

A rest is the release of the note before it. The voice renders a note's tail
under the op that follows, so a rest carries that note's filters, chain,
placement and modulations, and continues its note clock rather than starting
one: a placed note far away releases far away, and a `clock: Note` gain that
had reached zero stays there. The pad after the last note is the same rule.
A periodic wave keeps cycling into the rest, because that is what continuing
a clock means; a one-shot shape is `Env`.

## 2. A processor inside the voice

`Lowpass`, `Wavefolder`, `Binaural`. These concatenate into lists and run
inside the voice in a **fixed** order — oscillator, distortion, filters,
placement — that the pipe cannot change. They always did; the docs now say so.

A note's envelope — its attack, its decay, the ramp from the note before —
is a pure function of the sample index, evaluated per sample. The render is
therefore the same at every block size: live at 128 samples, printing at
12288, and in a test at 1024 are one render. (It used to be evaluated once
per block and drawn straight between block ends; a 62 ms attack printed as a
256 ms one.)

`Binaural` is the marker that renders a point's position into what a head
hears: an interaural delay, a head shadow, a pinna notch for height, a distance
law. It has to be explicit. The reference position is not an identity — the
fractional delay is a lowpass and the notch is a filter — so running it on every
point would change every piece that never asked. And kintaro wants `Xa` for the
eye with no ears at all.

## 3. A stage on the bus

`Delay`, `Reverb`, `Filter`, `Drive`, `Ring`, `Comb`, `Crush`, `Grain`, `Limit`,
`Room`, `Resonator`, `Loop`. These run **in pipe order** on the signal after the voice, and order is
part of the meaning: a delay into a reverb puts each repeat in the room, a
reverb into a delay repeats the room. Every parameter takes an `Lfo`. An instance
is identified by its written parameters together with the header's `l` and `f`,
so two points that reach the same downstream chain share one instance of every
stage on it.

### The room is a stage, and a send is `Overlay`

A send is a parallel copy of a signal at a different gain, and the language
already has parallel:

```
hall = { Overlay [Gm 1, Gm 1/2 | Room { size: 3/4, damp: 1/2 }] }
thing | Xa 1 | Za 2 | Binaural | hall
```

The dry arm goes to master as usual. The `Room` arm is a stage in pipe order,
fully wet, returning into whatever follows it, shared by everyone who writes the
same parameters. The send amount is the `Gm` on the copy and composes like any
gain. A hall is a def.

`Room` keeps exactly one line of difference from `Reverb`: it is fed by the
source, before the head — no distance law, no interaural delay, no shadow —
because a room's reverberant field does not fall with source distance while
an effect on the sound does. That is the only way the ratio of direct to
reverberant can become the distance cue, and it is the strongest one there is.

The language spells the send as a parallel copy, and the renderer does not pay
for one: a voice whose every op has a `Room` at the head of its chain is
matched to the voice it is a copy of, and the pair renders as one voice with a
send. Same written parameters, same room instance, however many voices send
to it — the composer chooses how many rooms there are by how many they write,
and a thousand voices into one room cost a thousand voices and one room.

## What is not in the language

Anything that is not one of the three. `Mod`, `At`, and `Room` as a declaration
each failed the test — they were slots without a law, or stages that ignored
their position — and each dissolved into the forms above. The old spellings
parse and mean the same thing; a test asserts they render bit-for-bit alike.

## Status

Everything above is built. The one thing outside this repository: kintaro's
layer-placement ops used to be spelled `Sm` `Xa` `Ya` `Rz`, and the point now
owns `Xa` and `Ya`. They are `LayerS` `LayerX` `LayerY` `LayerR` here, and the
five kintaro pieces that write them need the same rename. A per-figure pivot
for `Ry` is the one slot the design names and does not build.

## The eye and the ear

Position is a property of the point, not of the audio or of the visuals, so
both read it. A placed point carries its listener-space position onto the
`Op4D` the visualiser consumes, evaluated at each frame slice's own time, so a
moving point moves; an unplaced point falls back to the pan-and-pitch
projection every piece was drawn with before. The listener is the camera: on
the kintaro side a placed mark is drawn relative to the play camera's
transform, forward along its local `-z`, and the camera's own moves carry the
field with the head, exactly as the ear is carried. `Binaural` is what gives
the ear the position; the eye needs no ears.
