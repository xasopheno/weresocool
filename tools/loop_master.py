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

    python3 tools/loop_master.py endless.wav 24 out.wav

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


def loopify(x, cycle, overhang):
    """One cycle, with the audio that ran past it added back over its head."""
    body = list(x[:cycle])
    tail = list(x[cycle:cycle + overhang])
    for i in range(min(overhang, len(tail), cycle)):
        body[i] += tail[i]
    return body


def main():
    if len(sys.argv) != 4:
        raise SystemExit(__doc__)
    src, seconds, dst = sys.argv[1], float(sys.argv[2]), sys.argv[3]
    sr, chans = read_wav(src)
    cycle = int(round(seconds * sr))
    if len(chans[0]) < cycle:
        raise SystemExit(f'{src} is shorter than one {seconds}s cycle')
    overhang = len(chans[0]) - cycle
    out = [loopify(c, cycle, overhang) for c in chans]
    write_wav(dst, sr, out)

    def step(c):
        return abs(c[-1] - c[0])

    typical = sum(abs(out[0][i] - out[0][i - 1]) for i in range(1000, 2000)) / 1000
    peak = max(max(abs(v) for v in c) for c in out)
    print(f'{dst}: {seconds:g}s  {overhang / sr:.1f}s of tail folded back  peak {peak:.3f}')
    print(f'   step at the join: ' + '  '.join(f'{step(c):.4f}' for c in out)
          + f'   (typical inside: {typical:.4f})')
    worst = max(step(c) for c in out)
    if worst > typical:
        print('   WARNING: the join is still a bigger step than the piece itself')


if __name__ == '__main__':
    main()
