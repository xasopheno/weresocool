# live: pieces for a mic

Each of these is played, not run. Open one with the mic and play into it:

    weresocool ui live/arp.socool --mic --buffer 256

`Mic.f` is the pitch you play as a ratio of the piece's `f`, `Mic.g` your
level, `Mic.on` the gate. All three are continuous: the mic gives no note
starts, so these pieces follow rather than strike. See docs/control_surface.md, "Live input". Every file is silent
until you are.

| file | what it does with you |
|---|---|
| `arp` | sixteenths run the chord of the note you hold; a piano takes the root |
| `choir` | five mouths on your note: the chord that follows |
| `kit` | three drum skins your breath drives, picked by where you play; a sub under |
| `bells` | four bodies blown by your breath at your pitch: marimba, bar, bell, and one through a delay |
| `canon` | three players behind you, `Lag 1`, `2` and `4`, transposed: notes, not echoes |
| `storm` | the same horn in two weathers and a knob between them |
| `ghost` | a bowed bell two octaves under you, frozen grains, a swarm, a whistle on your breath |

`sax.socool` in the root is the first of these.
