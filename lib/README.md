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

Every kit runs at 120 (`l: 1/2`, 16ths at `Lm 1/4`) and its `main`
carries `pitch` and `speed` knobs. Every preset drum is written `Ctl {
… }` with its preset's own macro values, so each has knobs on the
surface that write back to the file: a kit is a place to start.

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
