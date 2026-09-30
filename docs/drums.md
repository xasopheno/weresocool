# Drums

WereSoCool has ten synthesized drums — `Kick`, `Snare`, `HiHat` (plus
`OpenHat`, the open variant), `Clap`, `Rimshot`, `Tom`, `Ride`, `Crash`,
`Shaker`, and `Cowbell` — built on physical modeling: Karplus-Strong
waveguides, 22-mode Bessel cymbal physics, stateful resonant filters,
velocity-dependent timbre, and analog-style saturation and compression.

Congas and bongos are `Tom` presets; tambourine, maraca and cabasa are
`Shaker` presets — same physics, different shell.

The design goal is **zero or one decision gets a great sound**:

```
Kick                      -- the signature voicing, ready to use
Kick 808                  -- a named preset
Kick 808 { tune: 1/2 }    -- preset + targeted overrides
```

Drums are ordinary oscillators: they respond to all language ops.
`bd | Fm 1/2` drops a kick an octave. `Gm` is **velocity** — it changes
timbre, not just level (soft hits round off, hard hits crack and saturate).

## Presets

Every preset is loudness-calibrated to within ~0.1 dB LUFS of its family,
so switching presets never blows up a mix. Unknown preset names are a parse
error that lists the available names.

### Kick

| Preset | Character |
|---|---|
| `wsc` (default) | The signature voicing: waveguide body, two-stage pitch knee, warm asymmetric saturation, punchy hump |
| `808` | Long sub boom — sine-dominant body, slow settle, almost no click |
| `909` | Dance-floor punch — single-exponential pitch drop, hard beater click, tight decay |
| `knock` | Trap kick — 808 bones, shorter, driven hard into the tape stage; knocks on small speakers |
| `acoustic` | Waveguide-dominant with wooden shell ring; a played drum |
| `dust` | Lofi — dark, soft, short; the kick on a worn record |

### Snare

| Preset | Character |
|---|---|
| `wsc` (default) | Crisp crack, balanced 4-band wires, lively velocity response |
| `808` | Tight dark snap — shaped noise burst more than drum |
| `909` | Tonal body + bright wide burst, punchy compression |
| `trap` | Bright, short, aggressive mid-band crack — the modern produced snap |
| `brush` | Head-dominant, long shell, soft beater — acoustic-adjacent |
| `dust` | Lofi — dark wires, low crack; sampled-off-vinyl |

### HiHat / OpenHat

| Preset | Character |
|---|---|
| `wsc` (default) | Balanced 22-mode shimmer and air |
| `808` | Dark metallic square-bank character — low modes favored, less air |
| `909` | Bright noisy sizzle — air-forward, crisp attack |
| `trap` | Tight tick built for rolls (`hh \| Lm 1/4 \| Repeat 4`) |
| `acoustic` | Looser live pair — longer ring, more modal beating |
| `dust` | Lofi — airless, dark, papery |

### Clap

| Preset | Character |
|---|---|
| `wsc` (default) | Balanced burst train + room tail |
| `808` | The iconic spread clap — slower bursts, resonant ~1 kHz, generous tail |
| `909` | Tighter and noisier — three fast bursts, brighter, shorter |
| `trap` | Bright layered snap — wide top band, sharp bursts |
| `dust` | Lofi — dark, papery, short |

Every clap's burst rhythm is randomized per hit — no two claps are identical.

### Rimshot

| Preset | Character |
|---|---|
| `wsc` (default) | Balanced woody-metallic "tock" |
| `808` | The tonal ping — higher, purer, slightly longer |
| `909` | Brighter click-forward rim — more stick, less ring |
| `acoustic` | The woody side-stick — low, fast, soft click |

### Tom

| Preset | Character |
|---|---|
| `wsc` (default) | The signature tom: waveguide body, wooden shell ring, a stick you can hear |
| `808` | The long tuned boom — sine-dominant, almost no stick |
| `909` | Tighter and drier, more beater |
| `acoustic` | A played drum — shell ring forward, broadband contact noise |
| `conga` | Hand drum: higher, faster, no stick — the bongo/conga voicing |
| `dust` | Lofi — dark, soft, short |
| `glass` | Bright crystalline ring — pitched modes, noise ≈ 0 |
| `doom` | Sub-tuned, very long, dark |
| `crush` | Bit-crushed and driven |
| `air` | Breathy wash, no transient |
| `snap` | Transient only, no tail |

### Ride

| Preset | Character |
|---|---|
| `wsc` (default) | Ping over wash — the stick reads, the body sustains |
| `909` | Bright machine ride |
| `acoustic` | A real ride: defined bell, long complex wash |
| `bell` | Bell-forward — the ping dominates |
| `dark` | Low and washy, ping pulled back |
| `glass` `doom` `crush` `air` `snap` | The character set |

### Crash

| Preset | Character |
|---|---|
| `wsc` (default) | Blooms — peaks ~21 ms in, then a long decay |
| `909` | Bright machine crash |
| `acoustic` | A struck cymbal, wide and long |
| `splash` | Small and fast — up and gone |
| `china` | Trashy, fast attack, ragged spectrum |
| `glass` `doom` `crush` `air` `snap` | The character set |

### Shaker

| Preset | Character |
|---|---|
| `wsc` (default) | Particles — a sample-and-hold grain over a jittered burst train |
| `tambourine` | Jingles ring on after the shake |
| `maraca` | Harder, drier, more shell |
| `cabasa` | Beads over metal — a rougher grain |
| `808` | Machine shaker |
| `glass` `doom` `crush` `air` `snap` | The character set |

### Cowbell

| Preset | Character |
|---|---|
| `wsc` (default) | Two detuned partials with a struck edge |
| `808` | The iconic pair of detuned squares |
| `acoustic` | A real bell — more inharmonic, longer clank |
| `glass` `doom` `crush` `air` `snap` | The character set |

## Produced: `pop`, `hiphop`, `club`

Every preset above models an instrument — a membrane, wires, a shell, a
circuit, ringing out. The drums on a modern pop, hip-hop or club record are
not that, and they measure differently in the same few ways every time. The
produced presets are built the way a producer builds a one-shot — oscillator,
envelope, clipper, filter — and tuned until they measure like the produced
kits in Logic's library (Trap Door, Atlanta, Platinum Cuts, Trap Heat,
Snapback, Boom Bap, Silverlake, Video Star), profiled with
`weresocool_analyze::drum_profile`:

| | a record measures | an instrument preset measures |
|---|---|---|
| kick | held within 3 dB to 50 ms, 40 dB down by 125–250 ms; peak over RMS 2.5–6.5 dB (clipped); 45–90% of its energy at 40–80 Hz, 10–45% at 80–160, under 2% above 640 | an exponential ring, 40 dB down at 0.5–1.4 s; peak over RMS 8–10 dB |
| snare | 10–50% of its energy at 160–640 Hz, most of the rest 1.25–10 kHz, almost none under 160; centred, a little width | mostly hiss above 2.5 kHz, left and right fully apart |
| clap | 1.25–2.5 kHz, 40 dB down by 60–240 ms | 320–1250 Hz, 450–750 ms |
| hats | all above 5 kHz, closed gone in 40–120 ms | a band of clang at 1.25–5 kHz |

| Preset | Kick | Snare | Clap | HiHat / OpenHat | Rimshot |
|---|---|---|---|---|---|
| `pop` | tight and round, clipped enough to square the shoulders | bright spray over a 200 Hz body | stacked hands, upper-mid | crisp 808 metal and air | a short wooden tock |
| `hiphop` | slammed: clipped into a block, the 150 Hz knock on top | fatter and lower, darker wires | darker, shorter | darker, a little longer | woodier |
| `club` | a higher, longer click, less clip, room for the bass | brighter, wider | a longer tail, wider | the brightest, the shortest | higher, a tick |

`Kick sub` is the long tuned 808 bass: a sine that holds for most of a second
under a small glide, with even harmonics from a biased clipper so it is still
there on a phone. Its note is the bass line — `Fm` moves it like any pitched
voice — and a written `Fm Lfo` over it is the slide.

The macros keep their meaning. On the kick, `body` is how hard it is clipped,
`length` how long it holds and how fast it is cut, `tone` where the lowpass
after the clipper sits, `attack` how much click. `Gm` is velocity here too: it
goes into the clippers as well as after them, so a soft hit is rounder as well
as quieter, and `Gm 2` drives them harder. (`Kick hiphop` is slammed hard
enough that even a soft hit stays square.)

The produced presets are loudness-matched to their family's `wsc` like every
other preset, so they are not louder; they are denser. `core/tests/
drum_profiles.rs` holds them to the ranges a record measures, and `-- --ignored
--nocapture` prints every preset's profile.

Kits: `lib/drums/pop.socool`, `hiphop.socool`, `club.socool`.

## The register anchor

Cymbals and shakers are unpitched, so reading the played note raw puts them
wherever the header happens to be — which is why the hi-hat needs `Fm 50` in
every kit. The five new drums anchor themselves instead:

```
f_base = base_pitch · tune · (note / 60)^pitch_track
```

`60` is `DRUM_REF_FREQ`, the canonical drum header every kit uses, so a
preset's `base_pitch` reads directly as "what Hz this drum sits at under a
standard header". `pitch_track` decides how much the played note moves it:

| Drum | `pitch_track` | What `Fm` does |
|---|---|---|
| `Tom` | 1.0 | A real interval. `Tom \| Fm 2` is an honest octave, and a three-tom kit is `Fm 2/3` / bare / `Fm 3/2` |
| `Cowbell` | 0.5 | Moves, but half as far as you ask |
| `Ride` `Crash` `Shaker` | 0.25–0.40 | Colours the metal without transposing it off the map |

So the new voices need no `Fm` in a kit unless you want one.

## The parameter model

Three layers, each overriding the one below:

1. **Explicit params** — `Kick { click_freq: 2000 }` pins a value exactly.
2. **Macro knobs** (0–1) — positions in the drum family's space. At the
   preset's own value a macro gives exactly the preset; from there it runs
   to the family's ends, in the parameter's own measure (ratios for times
   and frequencies). So `Kick 808 { length: 0 }` is a 30 ms choke and
   `length: 1` a three-second boom, and it is still an 808 at both — the
   preset is where you start, not how far you can go. See *How far a macro
   goes*.
3. **The preset** — supplies everything you didn't specify.

Macros per drum:

| Drum | Macros |
|---|---|
| Kick | `attack` (soft→clicky), `body` (thin→fat), `tone` (dark→bright), `length` (tight→boomy) |
| Snare | `attack` (soft→cracking), `wires` (dry→sizzly), `tone` (dark→bright), `length` (tight→ringy) |
| HiHat | `attack` (soft→clicky), `metal` (dull→shimmery), `length` (choked→open) |
| Clap | `attack` (soft→spitty), `spread` (tight→wide), `tone` (dark→bright), `length` (dry→roomy) |
| Rimshot | `tone` (woody→metallic), `length` (tick→ring) |
| Tom | `attack` (mallet→stick), `body` (thin→thick), `tone` (dark→bright), `length` (tight→booming) |
| Ride | `attack` (soft→pinging), `metal` (dull→shimmery), `length` (short→sustaining) |
| Crash | `attack` (swelling→immediate), `metal` (dull→shimmery), `length` (splash→long) |
| Shaker | `attack` (soft→spitty), `tone` (dark→bright), `length` (tick→long shake) |
| Cowbell | `tone` (dull→clangy), `length` (tick→clank) |

Presets also control *internal* engine behavior that has no parameter at
all — the kick's pitch-envelope shape (two-stage 808 knee vs. straight 909
drop), the cymbal's size and spectral tilt, the snare-wire resonance
frequencies, compressor settings. This is why `Kick 909` is a genuinely
different instrument from `Kick 808`, not the same machine with different
knob positions.

## How far a macro goes

A macro used to nudge its preset along a short line, and on many presets
the line was too short to hear: swept end to end, `Kick 808 { tone }`
changed nothing, `Snare wsc { length }` moved the decay from 274 to 280 ms,
`HiHat 909 { length }` could not open the hat. Now:

- **The preset is the rest point.** At the preset's own macro value every
  parameter is exactly the preset's, so a drum written at its preset's
  numbers sounds as it always did (the snapshot and loudness suites hold
  this).
- **The family is the range.** Toward 0 and 1 each parameter runs to the
  family's ends — set past what every preset in the family reaches, to the
  limits of the parameter: a kick's decay from 30 ms to 3 s, a closed hat's
  from a tick to an open wash, a clap's burst spacing from 1.5 to 90 ms.
  Times, frequencies and rates move in ratios; amounts in differences.
- **Each macro moves what its name says.** Where the parameter a macro
  drove could not be heard, it now drives the one that can: a kick's `tone`
  moves its body filter, its `attack` how far the pitch falls into the
  note; a hat's `metal` moves its air bands and highpass; a snare's
  `length` rings the wires out as well as the shell; a cowbell's `tone`
  moves its resonance.
- **`attack` is soft to hard across its whole travel.** Above the preset's
  attack it is the click; below it the whole drum fades in, over as much
  as 30 ms at 0 — a mallet or a hand instead of a stick.

`core/tests/drum_profiles.rs` holds every macro of every preset to it:
swept from 0 to 1, each moves the sound by at least 6 dB somewhere (a band
or a point of the envelope), `length` at least doubles the decay, and
`tone` does not go darker. `-- --ignored --nocapture print_macro_spans`
prints the whole table.

## Macros that move

A macro takes any value, and the drum reads it at each hit — so a drum can
move through its own space while the groove plays:

```
Snare pop { tone: [0, 1/2, 1] }                 -- a cell: steps once per step of its lane
HiHat pop { length: Rr(0..1) }                  -- a draw: a new length every hit
Kick pop { length: tide, tone: 1 - tide }       -- a wave: one tide on two macros
```

Written as a synth's mod matrix says it — a centre, a source, an amount —
it is a knob plus an amount times something that moves, in the value ring
every number position already has, and everything that can move is
something the language already had:

```
drift  = Lfo { rate: 1/8, depth: 1, shape: Walk }
strong = [1, 1/3, 2/3, 1/3]
build  = Lfo { rate: 1/32, depth: 1, shape: Saw }

Snare crush { tone: ^3/5 + 2/5 * Rr(-1..1), length: ^1/2 + 1/5 * build }
Gm strong | HiHat 909 { metal: ^1/2 + 1/4 * drift, length: ^1/6 + 1/3 * strong }
```

| what moves it | what it does |
|---|---|
| a draw, `Rr(-1..1)` | a new random value every hit, either side of the knob; `Rr(^-1..^1/4)` puts a knob on each end, so it leans — mostly one way, now and then the other |
| a cell, `[1, 1/3, 2/3, 1/3]` | one value per step, round and round with the `Repeat`: the accent row, written — and the same cell on `Gm` is the velocity that goes with it |
| a `Walk` Lfo | a slow, smooth random wander |
| a `Saw` Lfo at a slow rate | a ramp across a section, starting again each time round |
| `Accum n [ … ]` | the build as structure: each step compounds the last |

The same draw or wave written twice is two motions; named once (`r =
Rr(-1..1)`) and used twice, it is one — a snare brighter and shorter
together. A negative amount inverts it. In the UI a macro that moves has
its hits drawn on its knob and in a lane under it, the last four seconds
one bar per hit.

A cell steps and a draw rolls once per visit, as they do everywhere. A wave
(`name = Lfo { … }`, any shape: `Walk`, `Sh`, `Saw`, `Fn` …) is read on the
piece clock at the hit's onset and added to what the macro was written as,
kept inside 0 to 1. Only the macros move; `tune` and the specific overrides
take a cell or a draw but refuse a wave, because they are read once.

## Where a drum is

A drum is a point, so it is placed like one: `Xa` puts a hit left or right,
`Ya` up or down, `Za` further off, and `Binaural` takes it to the ears (see
`effects.md`, "Position"). The place is a slot like any other, so it takes
what a macro takes:

```
kick  = { Kick 909 | Binaural }                                   -- dead ahead
snare = { Snare wsc | Xa ^1/2 { name: "sway" } * sway | Binaural } -- sways on a Walk
hat   = { HiHat 808 | Xa ^3/4 * Rr(^-1..^1) | Binaural }          -- every hit somewhere new
hat | Xa -2/3 + 1 * strong                                        -- round with the accent cell
tom | Xa [1, 3/5, 1/5, -1/5, -3/5, -1] | Repeat 6                 -- tumbles across
snare | Xa -1 | Accum 16 [Fm 33/32 | Xa 1/8]                      -- a roll that crosses the head
```

Headphones. Keep the kick and anything sub-heavy dead ahead or unplaced:
there is nothing in a low sine for the ears to place, and `Binaural` at the
reference position is a little quieter than the plain note. Every style in
`lib/styles` places its kit this way.

## Specific overrides (full reference)

**Kick**: `tune`, `pitch_decay` (s), `pitch_range` (start multiple),
`amp_decay` (s), `saturation`, `hump` (punch pump depth), `shell` (wood
ring), `ks_mix` (waveguide blend), `click_amount`, `click_freq` (Hz),
`velocity_tilt` (how much Gm changes timbre).

**Snare**: `tune`, `shell_decay` (s), `wire_decay` (s), `wire_mix`,
`shell_tune` (bottom-head ratio), `attack_amount` (beater),
`shell_pitch_decay`, `shell_pitch_range`, `head_damping_ratio`,
`saturation`, `crack`, `crack_freq` (Hz), `ks_mix`, `velocity_tilt`.

**HiHat/OpenHat**: `tune`, `decay_rate` (per second), `shimmer`,
`brightness`, `attack_amount`, `ping_amount` (stick-on-bell tone),
`pitch_drop`, `velocity_tilt`.

**Clap**: `tune`, `saturation`, `velocity_tilt`.

**Rimshot**: `tune`, `attack_amount` (click), `velocity_tilt`.

**Tom**: `tune`, `pitch_decay` (s), `pitch_range` (start multiple),
`amp_decay` (s), `saturation`, `ks_mix` (waveguide blend), `attack_amount`
(stick), `shell` (wood ring), `velocity_tilt`.

**Ride**: `tune`, `decay_rate` (per second), `shimmer`, `brightness`,
`attack_amount`, `bell_amount` (the ping), `wash` (the body under it),
`velocity_tilt`.

**Crash**: `tune`, `decay_rate` (per second), `shimmer`, `brightness`,
`swell` (how far into the hit it peaks), `wash`, `velocity_tilt`.

**Shaker**: `tune`, `decay` (s), `density` (particles per shake),
`brightness`, `jingle` (rings on after — the tambourine axis),
`velocity_tilt`.

**Cowbell**: `tune`, `decay` (s), `ratio` (detuning between the two
partials), `attack_amount` (the struck edge), `velocity_tilt`.

## Kits

`kits/` contains ready-made kit files (`kit_808`, `kit_909`, `kit_trap`,
`kit_acoustic`, `kit_industrial`, `kit_minimal`, `kit_boom_bap`) — each
defines the full kit with mix staging, ready to copy or adapt:

| | |
|---|---|
| `bd` `sn` `hh` `oh` `cp` `rs` | kick, snare, closed and open hat, clap, rimshot |
| `lt` `mt` `ht` | low / mid / high tom — one voice at three registers |
| `rd` `cr` | ride, crash |
| `sh` `cb` | shaker, cowbell |

`kits/showcase.socool` plays every preset in every family in sequence.

A kit is just named definitions, so making your own is one line per drum:

```
bd = { Kick knock | Gm 0.65 }
sn = { Snare trap { crack_freq: 4500 } | Fm 4 | Gm 0.5 }
hh = { HiHat trap | Fm 55 | Gm 0.2 }

beat = {
    Overlay [
        Seq [bd, x, x, x, bd, x, x, x],
        Seq [x, x, sn, x, x, x, sn, x],
        Seq [hh, hh, hh, hh | Gm 0.3, hh, hh, hh, hh | Gm 0.6]
    ]
}
```

## Engine notes (for the curious)

- Drums are one-shots with a persistent note clock: a hit followed by
  `Fm 0` / `Silence` rings out naturally through the silence instead of
  cutting or retriggering.
- A new drum note on the same voice chokes the previous one — drum-machine
  behavior, which also means closed hats choke open hats inside one `Seq`.
- There are **no choke groups across voices**. `Ride` and `Crash` written on
  separate `Overlay` lines ring through each other, as do `OpenHat` and
  `HiHat`. Long cymbals make this much more audible than it used to be.
- Loudness calibration is enforced by tests
  (`verify_drum_balance`, `verify_preset_balance` in
  `src/testing/loudness_balance_test.rs`). If you change synthesis code,
  rerun `cargo test --release measure_preset_loudness -- --nocapture` for
  fresh `gain_trim` corrections.
- Preset values live in `weresocool_synth/src/presets.rs`; preset *names*
  in `ast/src/drum_presets.rs` (the parser validates against them).
