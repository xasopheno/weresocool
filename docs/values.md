# Values: the language, seen from the language

What the control surface did to WereSoCool, once the knobs are set aside.

## Two sorts

The language now has two kinds of thing, and a def is one or the other.

| | an **op** | a **value** |
|---|---|---|
| is | a transform on points | a number in a slot |
| written | `Fm 2`, `Seq [ … ]`, `pad`, `two(x)` | `2`, `3/2`, `^2`, `speed`, `1 + 8 * speed`, `Rr(-1..1)` |
| composes by | `\|` (the point ring: `Fm 2 \| Fm 3` is 6) | `+ - * /` (a ring too) |
| defined as | `pad = { … }` | `speed = ^2` |
| function | `two(v) = { Seq [v, v] }`: op → op | `spread(k) = { Fm 1 + k }`: a parameter is whatever the call passes |

They meet at the slot: `Fm <value>`. Nothing else crosses. Before this, the
value sort existed but was invisible: a number could only be a literal, so
there was nothing to say about it. Naming a value, and letting arithmetic
into number positions, made it a sort.

## What holds

- **One law.** A slot is a polynomial in time: a constant plus terms, each a
  depth times a product of waves. An `Lfo` contributes a term; a knob
  contributes a term whose wave is `table − number`; a value's arithmetic
  is arithmetic on the polynomial. `Gm ^2 | Gm 1/2` and `Fm Lfo { … } | Fm
  Lfo { … }` are decided by the same distributive law nobody had to write
  twice. Products of knobs (`speed * speed`) are product waves; the grid
  already knew how to read those.
- **Nothing at rest.** Every knob term is zero at its written number, so a
  piece with knobs prints byte-identical to the same piece with the numbers.
  Determinism was the engine's one hard rule and it survived: offline seeds
  the table from the source; live reads it; a print never sees a live
  session.
- **A value can wait for the visit.** A cell `[a, b, c]` steps once each
  time its op is played again (the `Repeat` iteration, the `Seq` child, the
  `Accum` step, innermost wins); a draw `Rr(lo..hi)` / `Rc(a, b, c)` rolls
  once per visit under `rand_seed`, keyed by where it is written — the same
  clock `Choose` reads. Cells and draws count visits, never points, so
  `Repeat n` is the take and the composer wrote it. `Accum n [step]`
  compounds its steps and each step is a visit: the walk. And a value can
  read *where* the visit is: `Bar.accent` is how strong this step is in
  the innermost `Repeat` or `Seq` (1 on the one, then the half, the
  quarters …), `Bar.build` how far through the outermost `Repeat`, each
  0 to 1. So `Gm 1/2 + 1/2 * Bar.accent` is velocity following the meter,
  on any voice — the third kind of thing a value waits for, beside the
  cell and the draw, and the whole of what a drum machine's accent and a
  sequencer's build are.
- **Randomness has two clocks.** Draws at normalization (`Rr`, `Rc`,
  `Choose`) are fixed by `rand_seed` and position. Draws at play (`Sh`,
  `Walk`, `sh()` in a `Fn`) are seeded by the cycle index. A knob scales the
  second kind and cannot re-roll the first — unless it is the seed itself,
  which is a structural knob: turning it rewrites the file, and the reload
  is the re-roll.
- **`Fn` is the escape hatch.** The ring is closed under `+` and `×` and
  nothing else. `Fn` reads named values, so a threshold, a root, `1/(1+k)`
  live there, on the wave, at grid rate. The ring stays small because `Fn`
  exists.

## Values import

A file's named values come with it, under its name, the way its defs do:
`import kit.socool` makes its `swing` the value `kit.swing`. A value that
reads another of the file's own is renamed with it, so it still finds it. A
name inside an imported value's `Fn` source is the one exception: an `Fn`
identifier has no dot, so an imported `Fn` should read only `x`, `t`, `k`.

## What is rough

1. **Two kinds of knob.** A knob on a wave slot is a wave; a knob on a
   constant (`Lm ^2`, `rand_seed: ^19`) is structural and rewrites the
   file on release. The surface marks the difference; the language does
   not, and probably should not.
2. **Names are late-bound, except where a number is read at parse.** A
   name in a slot, a length, an Lfo key, a `Fn` or an argument is looked
   up when the piece is normalized, so a value may be defined below its
   use and a function may take one (`spread(k)`, `phrase([1, 3/2])`,
   `phrase(motif)`). A number a drum, a shape, `AD` or the header reads is
   fixed at parse, so a name there is defined above it, with a message
   that says so.
3. **`Fn` substitution is textual.** A name in a `Fn` becomes, at the
   visit, its number, its cell's element, its roll, or its knob spelled
   with `@slot` leaves. It works and it is honest about what it is, but
   `@3` in a printed `Fn` is an implementation showing. `Fn` could carry a
   resolved expression instead of a string.
4. **A function's argument that is arithmetic needs a name.** `phrase(c)`,
   `phrase([1, 3/2])`, `corner(1/24)` are arguments; `phrase(2 * c)` is not
   yet, because `(` opens an op there. `k = 2 * c` first.
5. **No unary minus in values.** `-1` is a token; `- speed` is not. `0 -
   speed` or `-1 * speed` works. Small.
6. **Bus-stage Lfo keys take no knob.** The bus `LfoDef` is the old fixed
   struct; the point slots' `Wave` grew knob polynomials, the bus one did
   not. Mechanical to add.
7. **The mic is three values, not a sort.** `Mic.f`, `Mic.g`, `Mic.on`
   are knobs on reserved slots a tracker writes (see the control surface
   doc, "Live input"). They ride the polynomial like any knob, so nothing
   downstream knows they are live. A print reads them at their written
   numbers, as it reads every knob: someone holding `f` at a level of 1.
   `Lag t` moves the clock every wave on a point reads, which is what
   `phase` was for one Lfo, made an op so it composes: `Seq [Silence t,
   x]` moves a point in time, `x | Lag t` moves the world it hears.

## If the sorts were taken seriously

A def is `name = <op>` or `name = <value>`. A function is `name(params) =
<op>` with params bound by kind. Every number position is a value; the
ones that cannot vary in time reject a knob, not a name — that part is
done. Randomness is a value (`Rc`) or a wave (`Sh`); a cell is a value that
steps; a knob is a wave, or a rewrite. `Fn` is a value-to-value function written in a smaller language,
and could become a def kind of its own (`gate = Fn \`…\``) reusable across
slots. That is the whole language: points, ops over points, values in
slots, waves as values that move. It is already most of the way there; the
list above is the rest.

## An Lfo is a value

```
w = Lfo { rate: 1/32, depth: 1, shape: Tri }
pad = { Saw | Fm 1 + w / 4 | Delay { mix: 1/3 + w / 3 } }
```

A value def may be an `Lfo` block. The wave then rides wherever the
name goes: onto a point's slot, a filter's cutoff, a bus stage's key. `Fm 1 + w` is the same point as `Fm Lfo { base: 1, … }`.
The arithmetic is linear — a wave times a number, a wave plus a knob — and
a wave times a wave (`w * v`) is their product, as it is on a point.
A bus stage's key takes any of it, on either clock. An Lfo's own `rate`,
`depth` and `phase` cannot ride a wave.

## Going between two things

There is no scene mechanism. A scene is a value, and the piece is written
in terms of it:

```
x = ^0 { max: 1, name: "storm" }
calm  = { Overlay [bell, kick | Gm 1/2] }
storm = { Overlay [bass | Filter { cutoff: 2 + 10 * x, res: x }, hats, keys] }
main  = { Overlay [calm | Gm 1 - x, storm | Gm x] }
```

Whole arrangements cross by gain; any parameter interpolates where you
write it so; `x` is a knob, an `Lfo`, a number, a draw. Nothing is
addressed by name, so nothing breaks when a def is renamed or a second
`Delay` appears.
