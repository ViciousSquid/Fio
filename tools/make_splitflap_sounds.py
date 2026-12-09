"""Cut the split-flap clatter (assets/sounds/splitflap_*.wav) from a recording.

    python tools/make_splitflap_sounds.py RECORDING [OUT_DIR]

RECORDING is a recording of a real split-flap board changing (any format
ffmpeg reads; the one used is "Split Flap Display" from Pixabay's freesound
community, under the Pixabay Content License). Each board change in it
starts with every flap going at once and thins out to the last few.

From it come grains of GRAIN seconds, three takes each, by how loud the
clatter is where they are cut: ``many`` (the whole board turning), ``some``
and ``few`` (the last cells landing). engine.logic_gui plays one every
BOARD_SOUND_STEP while a board turns, the density chosen by how many flaps
are falling.
"""

import os
import subprocess
import sys
import wave

import numpy as np

RATE = 22050
GRAIN = 0.24
FADE = 0.012
TAKES = 3
#: RMS bands (of full scale) a grain's window must lie in, per density.
BANDS = {'many': (0.11, 1.0), 'some': (0.045, 0.075), 'few': (0.012, 0.028)}
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                   'assets', 'sounds')


def read(path):
    raw = subprocess.run(['ffmpeg', '-v', 'error', '-i', path, '-ac', '1', '-ar', str(RATE),
                          '-f', 's16le', '-'], check=True, capture_output=True).stdout
    return np.frombuffer(raw, np.int16).astype(np.float64) / 32768.0


def grains(samples, band, count):
    """*count* grains whose RMS lies in *band*, spread through the
    recording (each from a different stretch of it)."""
    n = int(GRAIN * RATE)
    starts = range(0, len(samples) - n, n // 2)
    fits = [s for s in starts if band[0] <= np.sqrt((samples[s:s + n] ** 2).mean()) < band[1]]
    if len(fits) < count:
        raise SystemExit(f'only {len(fits)} grains in band {band}')
    picks = [fits[int(i * (len(fits) - 1) / max(1, count - 1))] for i in range(count)]
    fade = np.ones(n)
    f = int(FADE * RATE)
    fade[:f] = np.linspace(0, 1, f)
    fade[-f:] = np.linspace(1, 0, f)
    return [samples[s:s + n] * fade for s in picks]


def write(path, samples, peak):
    data = (np.clip(samples / peak * 0.9, -1, 1) * 32767).astype(np.int16)
    with wave.open(path, 'wb') as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(data.tobytes())


def main(recording, out=OUT):
    samples = read(recording)
    peak = np.abs(samples).max() or 1.0
    os.makedirs(out, exist_ok=True)
    for name, band in BANDS.items():
        for take, grain in enumerate(grains(samples, band, TAKES), 1):
            path = os.path.join(out, f'splitflap_{name}_{take}.wav')
            write(path, grain, peak)
            print(path)


if __name__ == '__main__':
    main(*sys.argv[1:])
