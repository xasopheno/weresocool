# Bus effects: `Delay`, `Reverb`, `Lfo`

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

`cross: 1` makes the delay ping-pong; `damp` darkens each repeat / the tail.
Every ratio is clamped to its range at render time; feedback tops out at
0.98 so a runaway line decays instead of growing.

An unknown key is a parse error that names the valid keys.

## Modulation

Any key takes a value or a value wobbled by an LFO:

```
Delay { time: 1/8 ~ Lfo { rate: 1/4, depth: 1/64, shape: Tri, phase: 1/4 } }
```

- `rate` is in cycles per `l`, so a faster piece wobbles faster with it.
- `depth` is the peak excursion in the key's own units.
- `shape` is `Sine` (default), `Tri`, `Saw` or `Square`.
- `phase` is a starting offset in cycles.

The LFO reads the piece clock (the absolute sample position), so a render
prints the same modulation offline, live, and at any buffer size. An LFO on
a delay `time` is a chorus/flanger.

## Instances and sharing

An effect instance is identified by its written parameters. Two points that
reach the same downstream chain share one instance of every effect on it:

```
Overlay [ a | Delay { time: 1/4 }, b ] | Reverb { size: 3/4 }
```

puts `a` through the delay into the *same* reverb `b` reaches directly, and
`melody | space` twice is one delay fed by both lines — one module, two
cables in. Both effects are linear, so sharing is inaudible; it just keeps
the instance count down and lets a tail survive a watch-mode re-parse.

Chain order is signal order: `| Delay | Reverb` is not `| Reverb | Delay`.

## What this is not

Effects do not touch note envelopes, and a point's own `Lm` does not scale a
delay time (only the piece's `l` does, like a filter cutoff follows `f`).
Per-voice parameter modulation (an LFO on a `Lowpass` cutoff) and
audio-rate cross-modulation between named voices are the next milestones.
