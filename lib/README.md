# lib

Sounds and effects to import. Every file is a kit of one texture: a few
defs that span what that sound can do, and a `main` that is one groove
with all of them playing together. Run a file on its own —
`weresocool ui lib/tones/bell.socool` — and it loops; import it into a
piece and use the parts:

```
import lib/tones/bell.socool
import lib/fx/space.socool as space

main = { Fm [1, 5/4, 3/2] | bell.tone | Lm 2 | Repeat 4 | space.hall }
```

A def named `tone` (or the sound's own name) is the timbre: put it after
the pitch and before the length. An effect goes after the phrase. Every
file's header is its own; the importing piece's `f` and `l` win, and the
sounds are written relative to them — `Fm 1` is your pitch, `cutoff` is a
ratio of your `f`, `time` is in your `l`. Keys worth turning carry `Ctl`,
so they show in the ui under `file.def`. Library files use `^` and inline
`Lfo`, never a named value: values do not import.

## tones

| file | defs |
|---|---|
| `bell` | `tone` struck church bell · `bowed` |
| `glass` | `tone` struck wineglass · `rub` a finger on the rim |
| `marimba` | `tone` · `vibes` with tremolo · `kalimba` |
| `string` | `pluck` Karplus with a lowpass in the string · `bowed` · `cello` |
| `brass` | `tone` FM horn that blooms · `muted` · `stab` |
| `reed` | `tone` clarinet · `oboe` · `harmonica` |
| `organ` | `tone` drawbars with a rotor · `pipe` with chiff · `wurli` |
| `pad` | `tone` three detuned saws breathing · `choir` · `sub` |
| `pluck` | `harp` · `guitar` with a body · `koto` bending down · `banjo` |
| `keys` | `piano` hammer on a stiff string · `harpsichord` · `clav` · `toy` |
| `voice` | `ah` `oo` `ee` formant banks · `throat` |
| `flute` | `tone` with chiff · `shaku` · `pan` · `whistle` |
| `synth` | `acid` · `supersaw` · `pwm` · `sync` |
| `mallets` | `xylo` · `glock` · `celesta` · `tubular` · `music_box` |
| `bass` | `sub` · `reese` · `fm` · `pluck` · `wobble` |
| `lead` | `scream` ladder into a feeding room · `whistle` · `brassy` · `square` |
| `ambient` | `sea` · `rain` · `glass_drone` frozen · `evolve` a body brightening over a minute |
| `fmbells` | bells from two operators: `bell` · `glass` · `gong` · `chime` · `sub_bell` |
| `waveforms` | drawn shapes: `half_sine` · `stairs` · `chirp` · `morph` · `pulse_train` |

## dark

| file | defs |
|---|---|
| `drone` | `tone` saws into a ladder past its edge · `throat` folded · `swarm` nine detuned |
| `howl` | `tone` a filter singing on its own · `feedback` a room past unity · `scream` a folded loop |
| `rust` | `tone` iron bar with a fold · `wire` a comb that will not die · `grind` crush + ladder |
| `abyss` | `tone` sub with a resonator far above · `tape` granular drift · `pulse` a kick held as a note |
| `ghost` | `tone` a walking sine in a shimmering hall · `breath` · `whistle` |
| `machine` | `tone` pulse train, resonator, crusher · `engine` · `belt` · `alarm` |
| `insects` | `chirp` · `cicada` · `swarm` granular · `cricket` |
| `broken` | `stutter` frozen grains on a square · `glitch` · `tape` · `static` |
| `chant` | `tone` a walking mouth · `overtone` · `choir` · `bell_room` |
| `signal` | `sonar` · `radio` · `morse` · `numbers` |
| `ritual` | `drum` · `throat` · `bell` · `breath` |
| `noises` | `white` · `pink` · `brown` · `gust` · `crackle` · `hum` |

## drums

Every kit runs at 120 (`l: 1/2`) with every lane a `Seq` fitted to a
`bar` or `two` ruler, and its `main` carries `pitch` and `speed` knobs.
Every preset drum is written `Ctl { … }` with its preset's own macro
values, so each has knobs on the surface that write back to the file: a
kit is a place to start. Each kit is placed for headphones the way its
instruments would stand (`Xa … | Binaural`, a knob for where), and every
drum moves a little from hit to hit — a tone or a length on a draw or a
`Walk`, a stroke landing harder or softer — with `rand_seed` as the take.
Each kit has its room or its echo as a def of its own (`room`, `plate`,
`slap`, `hall`, `stutter`, `air`), every number a knob and a `⏻` on its
mix, put where the style would put it: on the snare and the clap and not
the kick, on everything but the grain.

| file | defs |
|---|---|
| `kick` | `sub` · `punch` · `boom` on a bar of metal · `click` |
| `snare` | `tight` 909 · `fat` 808 in a room · `crack` trap · `brush` · `ghost` · `rim` |
| `hat` | `closed` · `open` · `tight` · `dark` · `ride` · `crash` · `shaker` |
| `perc` | `tom` with a pitch fall · `conga` · `wood` · `gong` |
| `kit` | the 909s: `kick(p)` `snare(p)` `hat(p)` `open(p)` `clap(p)` `ride(p)` — each takes its `Gm` cell |
| `electro` | the 808s: `kick` · `snare` · `hat` · `open` · `clap` · `cowbell` |
| `metal` | a gamelan: `gong` · `kenong` · `saron` · `anvil` · `cymbal` |
| `hand` | `tabla` bending · `djembe` · `udu` · `frame` |
| `acoustic` | the acoustic presets in a room: `kick` · `snare` · `tom` · `floor` · `ride` · `crash` |
| `trap` | `boom` an 808 that slides · `snare` · `rim` · `hat` · `openhat` · `roll` |
| `breaks` | a dusty kit: `kick` · `snare` · `ghost` · `hat` · `vinyl` · the `dust` chain itself |
| `industrial` | `kick` folded · `snare` crushed · `slam` a sheet of metal · `hiss` · `pipe` · `stomp` a loop past unity |
| `toms` | `roto` · `timbale` · `taiko` · `rack` · `floor` · `bongo` |
| `latin` | `clave` · `cowbell` · `agogo` · `conga` · `slap` · `bongo` · `timbale` · `cabasa` · `shaker` · `guiro` |
| `glitch` | `tick` · `zap` · `bit` · `grain` · `blip` · `crackle` |
| `dub` | a kit with its rooms: `kick` `snare` `rim` `hat`, the `spring` and `tape` they are sent to, and `mix` |
| `physical` | all loops: `block` · `bottle` · `spring_hit` · `ping` · `hollow` |
| `pop` | the produced kit at about 100: `kick` `snare` `clap` `hat` `open` `rim` — held, clipped, measured against records (docs/drums.md, *Produced*) |
| `hiphop` | the produced kit, half time at about 140: `kick` slammed, `boom` the 808 bass and its `slide`, `snare` `clap` `hat` `open` `roll` |
| `club` | the produced kit, four on the floor at about 124: `kick` `clap` `snare` `hat` `open` `rim` |

## styles

Whole grooves in styles that live on the interesting edge of electronic
music — each built around the techniques the style is known for, not just
its drum sounds. Every drum moves from hit to hit around its knob
(`tone: ^1/2 + ^1/4 * Rr(^-1..^1)`: see docs/drums.md, *Macros that move*), and
every kit is placed for headphones — the kick dead ahead, the rest where the
style puts them and moving as it plays (`Xa … | Binaural`: see *Where a drum
is*), with a knob on how far. All in A (`f: 55`), each with `pitch` and
`speed` knobs and a `Gm` fader on each slow voice; the ones that roll dice
have `rand_seed` on a knob, and turning it is another take.

| file | in the spirit of | what it does |
|---|---|---|
| `footwork` | Machinedrum, Chicago footwork | 160; a kick in 3+3+4+3+3 against claps in four and hats in triplets, 808 toms tumbling in triplets, an 808 sub under the kicks, and a half-time minor-ninth pad that ducks on every beat |
| `breakcore` | Venetian Snares | 7/4 at about 190; an Amen-shaped break a bar and three quarters long, a folded kick, snare rushes that double in speed and rise into the barline, bars shoved up and down in pitch, and a slow Hungarian-minor string elegy under it |
| `drill` | Aphex Twin, drill 'n' bass | 175; beats one and three anchor, every other beat is a dice roll among edits (fives falling in pitch, sevens dying away, 64th-note snare climbing, a two-octave snare dive, a hole), under a Lydian pad, a music-box FM bell and a wandering reese |
| `eleven` | drill, in eleven | drill's kit, edits and rooms imported, and the bar rewritten: eleven beats grouped 4 4 3 · 4 4 3 · 4 3 4 · 3 4 4 across a four-bar phrase, every group opening on the boom and answering with the back, the dice between; the music box and the chords written to the same groupings |
| `acid` | Aphex Twin, analog acid | 130 swung; a 303-style line with a resonant envelope snapping open on every note and a second filter walking on its own, accents, octave jumps, 909 kick and clap, 808 hats rolling into every fourth bar, an 808 cowbell |
| `brokenbeat` | Thundercat, Brainfeeder | 92; drums leaning back (swung hats, the snare a hair late, ghosts), FM electric piano comping on a major ninth, a minor ninth, a major seventh ♯11 and a borrowed minor six, and a chorused bass high on the neck running through the chords |

## fx

| file | defs |
|---|---|
| `space` | `hall` · `room` · `plate` · `shimmer` · `frozen` |
| `delay` | `dub` · `pingpong` · `tape` · `infinite` (past unity, folded) |
| `color` | `warm` · `fold` · `crush` · `ladder` · `telephone` |
| `motion` | `chorus` · `tremolo` · `autopan` · `wah` · `stutter` |
| `loops` | `karplus` · `howl` · `resonate` · `hall_loop` |
| `granular` | `cloud` · `freeze` · `octave` · `reverse` · `scatter` |
| `weird` | `bell_ring` · `robot` · `metallize` · `wreck` · `ghost` |
| `stereo` | `wide` · `haas` · `spin` · `place` binaural · `narrow` |
| `filters` | `formant` · `phaser` · `comb_sweep` · `notch_sweep` · `resonant` |
| `retro` | `lofi` · `tape_sat` · `radio` · `am` · `dictaphone` |
| `dynamics` | `pump` · `gate` · `squash` · `swell` per note · `chop` per note |
| `pernote` | bus stages that restart with every note: `sweep` · `scrape` · `bloom` · `wow` · `decay` |

## deep

Thirteen ways to put a floor a long way below you. Not thirteen flavours of
drone: thirteen different mechanisms, one per file, each of which has been measured to
do what its comment says. HEADPHONES, all of it: every voice is placed for a
head (`Xa` `Ya` `Za` `Ry` `Binaural`), the harmonics in a ring about you with
the higher ones higher up, the whole ring turning once every ninety seconds
(`turn`), and where the pitch falls the ring sinks below you by the same
octaves (`sink`) and never arrives; the room is a `Room` send that keeps its
level while the direct sound goes (`hall`), which is the strongest distance
cue there is. Loud and dark still.
Every number worth turning is a knob, and where one number drives many voices
it is one named value they all read — `endless`'s `bob`, `span` and `detune`
turn all fourteen voices together and the loop's identity holds; `air`'s two
combs share one `fall`; `choir`'s ten breaths share one `weather`. Each voice
has its fader, each room is a knob group with a switch, and the pieces with a
draw in them (`floor`'s knocks, `sink`'s passes) have `rand_seed` as the take.

| file | mechanism | defs |
|---|---|---|
| `endless` | Shepard–Risset: octave-spaced sines glide down under a window fixed in frequency, so the spectrum never moves and the pitch always falls. The loop is an identity, not a fade | `fall` · `rise` · `both` · `deep` |
| `residue` | the missing fundamental: harmonics 6–13 of a tone that is never sounded, all sliding down together so the tone the ear invents slides out of hearing with them. One `fall` drives every partial | `stack` · `fall` · `implied` · `anchor` · `raw` |
| `bloom` | the same invented bottom, spectrally full: twenty harmonics under a bandpass that wanders through them, so the timbre breathes while the pitch does not. More harmonics of one spacing is MORE evidence for the fundamental, so the residue is stronger than `residue`'s | `bloom` · `fall` · `anchor` |
| `chord` | three invented bottoms at once — 40, 50 and 60 Hz, a major triad, none of them present. A chord in a register where nothing plays; where two combs share a partial they beat, and that is all its motion | `chord` · `fall` · `anchor` |
| `air` | the same series out of noise instead of tones: two combs impose it on broadband air, then the bottom of it is filtered away. A pitch made of resonances, with the breath still on it | `air` · `anchor` |
| `choir` | residue's stack with a body: harmonics 4–13 (so the 7th, 11th and 13th are in it), each a pair of detuned saws breathing at its own prime period, under a fixed lowpass the stack falls through. The fall bobs a fifth of an octave either side of its line | `stack` · `pair` · `fall` · `choir` · `anchor` |
| `pivot` | harmonic motion: ten chords, each a stretch of the series of a different absent root (40 → 32 → 26.7 → 32 → 24 → 20 …). Five to nine tones are held through every change, so the notes stay and the floor under them is renamed lower; a lower root is a denser series, so it gets richer as it goes down. Generated by `tools/deep_pivot.py` | `pivot` |
| `undertow` | the mirror: the undertone series of 640 Hz, fifteen strands arriving one at a time, each lower, all ringing one shared overtone they hang from. Depth added, not travelled | `voice` · `undertow` |
| `floor` | the reflector recedes: a delay whose time grows from 25 ms to 1.8 s, which is the only cue there is for how far away the ground is | `knock` · `receding` · `void` · `sinking` |
| `sink` | binaural: the pinna notch slides from 11 kHz to 6 kHz as a voice goes below you, air closes over it, the room stays while the direct sound goes. Or the world climbs past you instead | `dive` · `rise` · `pass` · `ground` |
| `throb` | the body's own rates: 0.1 Hz breath (baroreflex resonance), a 6 Hz monaural beat (the one that measurably drives the cortex), 22 Hz felt in the chest | `breath` · `pulse` · `split` · `pressure` · `deepening` |
| `slower` | a Risset rhythm: seven pulse trains an octave of tempo apart, each halving every 24 s, so every pulse you follow is slowing and the ensemble never bottoms out | `tempo` · `struck` · `under` |
| `weight` | the other axis: heavy is contact and inertia and a sagging bottom, weightless is no transient, no fundamental and no silence. Crossfaded, either direction, across two and a half minutes | `heavy` · `mass` · `contact` · `weightless` · `float` · `lifting` · `sinking` · `opening` |

The two illusions — `endless` and `slower` — work the same way and are worth
reading together. A window fixed in frequency (or in tempo) means the sound as
a whole is stationary, while every part of it moves in one direction. The ear
follows the parts. Repeat the note and it goes on forever, because after one
cycle each part has arrived exactly where its neighbour started: the seam is
an identity and there is nothing to hide.

Slow is the whole folder; heavy or weightless is `weight`, and the other six
lean: `floor` and `throb` are heavy, `endless` and `slower` are weightless,
`residue` and `sink` are either depending on what you put through them.

What is honest about the research: the Shepard–Risset glissando has been shown
to move people's posture and to produce vection and reported vertigo, against
noise and phase-scrambled controls. Slow breathing near 0.1 Hz is the
best-supported thing in `throb`. A monaural beat drives a stronger
steady-state cortical response than a binaural one. That a binaural beat
entrains you into a state is NOT well supported — systematic review finds the
EEG evidence inconsistent — so `split` is offered for how it feels, which is
a throb inside the head rather than in the room. Infrasound as dread is
thinner still, and the engine silences any voice under 20 Hz anyway.
