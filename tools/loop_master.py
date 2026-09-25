#!/usr/bin/env python3
"""Master a rendered piece into a file that loops forever.

Some pieces in `lib/deep` are built so that one cycle maps exactly onto the
next: after a cycle, every component has arrived where its neighbour began, so
the SPECTRUM at the seam is identical. That is not the same as the WAVEFORM
being continuous, and it is not enough for a player. Two things spoil a naive
trim:

  * the reverb tail runs on past the cycle, so cutting at the cycle drops it and
    the loop restarts dry;
  * the phases at the cut do not line up with the phases at the start.

Measured on `endless`: trimming at 24.000 s left a sample-to-sample step of
0.15 at the join against 0.005 typical inside the piece — an audible click every
lap. Folding the overhanging tail back over the head instead brings it to
0.0001, below the piece's own noise.

    python3 tools/loop_master.py piece.wav 24 piece_loop.wav

The source must be ONE cycle of the piece followed by nothing but its tail:
everything after the cycle is folded back over the head, lap after lap if the
tail is longer than a cycle. A source that plays the cycle twice would be
folded onto itself and doubled, so a tail longer than a cycle stops the run
unless `--long-tail` says it is really a tail.

Refuses to write a loop that peaks above 1.0 — folding adds, and a clipped
seam clicks every lap. Turn the piece down and render again.

Reads and writes 32-bit float WAVE (what `weresocool print` emits).
"""
import struct
import sys


def read_wav(path):
    b = open(path, 'rb').read()
    p, sr, ch, bits, tag, data = 12, 48000, 2, 32, 3, None
    while p < len(b):
        cid, sz = b[p:p + 4], struct.unpack('<I', b[p + 4:p + 8])[0]
        body = b[p + 8:p + 8 + sz]
        if cid == b'fmt ':
            tag, ch, sr, _, _, bits = struct.unpack('<HHIIHH', body[:16])
            if tag == 0xFFFE:
                tag = struct.unpack('<H', body[24:26])[0]
        elif cid == b'data':
            data = body
            break
        p += 8 + sz + (sz & 1)
    if data is None:
        raise SystemExit(f'{path}: no data chunk')
    n = len(data) // (ch * bits // 8)
    if tag == 3:
        f = struct.unpack('<%df' % (n * ch), data[:n * ch * 4])
    else:
        w = {16: 'h', 32: 'i'}[bits]
        f = [v / 2 ** (bits - 1) for v in struct.unpack('<%d%s' % (n * ch, w), data)]
    return sr, [list(f[c::ch]) for c in range(ch)]


def write_wav(path, sr, chans):
    inter = [v for frame in zip(*chans) for v in frame]
    raw = struct.pack('<%df' % len(inter), *inter)
    hdr = (b'RIFF' + struct.pack('<I', 36 + len(raw)) + b'WAVEfmt '
           + struct.pack('<IHHIIHH', 16, 3, len(chans), sr, sr * 4 * len(chans),
                         4 * len(chans), 32)
           + b'data' + struct.pack('<I', len(raw)))
    open(path, 'wb').write(hdr + raw)


def loopify(x, cycle):
    """One cycle, with all the audio that ran past it wrapped back over it."""
    body = list(x[:cycle])
    for i in range(cycle, len(x)):
        body[i % cycle] += x[i]
    return body


def main():
    args = [a for a in sys.argv[1:] if a != '--long-tail']
    long_tail = len(args) != len(sys.argv) - 1
    if len(args) != 3:
        raise SystemExit(__doc__)
    src, seconds, dst = args[0], float(args[1]), args[2]
    sr, chans = read_wav(src)
    cycle = int(round(seconds * sr))
    if len(chans[0]) < cycle:
        raise SystemExit(f'{src} is shorter than one {seconds}s cycle')
    overhang = len(chans[0]) - cycle
    if overhang > cycle and not long_tail:
        raise SystemExit(
            f'{src} runs {overhang / sr:.1f}s past the {seconds:g}s cycle — longer than a '
            'cycle. If that is a second pass of the piece, render one cycle; if it is '
            'really all tail, pass --long-tail.')
    out = [loopify(c, cycle) for c in chans]
    peak = max(max(abs(v) for v in c) for c in out)
    if peak > 1.0:
        raise SystemExit(f'{dst}: folded loop peaks at {peak:.3f}, over 1.0 — not written')
    write_wav(dst, sr, out)

    def step(c):
        return abs(c[-1] - c[0])

    window = range(min(1000, cycle // 2), min(2000, cycle))
    typical = sum(abs(out[0][i] - out[0][i - 1]) for i in window) / max(1, len(window))
    print(f'{dst}: {seconds:g}s  {overhang / sr:.1f}s of tail folded back  peak {peak:.3f}')
    print(f'   step at the join: ' + '  '.join(f'{step(c):.4f}' for c in out)
          + f'   (typical inside: {typical:.4f})')
    worst = max(step(c) for c in out)
    if worst > typical:
        print('   WARNING: the join is still a bigger step than the piece itself')


if __name__ == '__main__':
    main()
