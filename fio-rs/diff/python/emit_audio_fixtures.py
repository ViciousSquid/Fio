"""Emit the audio layer's positional-mix fixture for fio-audio.

Run from the Python Fio repository root:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_audio_fixtures.py

``engine/view_audio.py``'s real ``_process_sound_queue`` is driven with one
request per case and a fake pygame sound whose channel records what
``apply_mix`` sets on it (``set_volume(v)`` or ``set_volume(l, r)``); the
camera is ``engine.camera.Camera`` placed and turned for the case. Each
case also records ``_spatial_sound_mix``'s ``(gain, left, right)``. A
looping owned request is played, then the camera moves and the queue is
processed again with no request: the tracked loop's remix is recorded too.

Output: ``fio-rs/diff/fixtures/audio/spatial.json``.

Also ``decode.json``: every shipped sound in ``assets/sounds`` as pygame
decodes it (SDL's dummy audio driver, so no sound card is needed), 16-bit
stereo, twice: at the file's own rate (``native``: the decoder alone) and at
the game's 44.1 kHz (``mixed``: decoder and SDL's resampler). Each is
summarised: length in frames, and per channel the peak, the RMS and the RMS
over each tenth of a second, as fractions of full scale.

And ``ogg.json``: the same of the tones in ``ogg/`` (made here with ffmpeg
when they are not there), as pygame plays them: whole, one after another in
one file, and cut short or damaged in the middle.
"""
import json
import math
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'audio'))


class _Channel:
    def __init__(self):
        self.calls = []

    def set_volume(self, *args):
        self.calls.append([float(a) for a in args])

    def stop(self):
        self.calls.append('stop')


class _Sound:
    def __init__(self):
        self.channels = []

    def play(self, loops=0):
        ch = _Channel()
        self.channels.append(ch)
        return ch


class _GameState:
    def __init__(self):
        self.queue = []

    def consume_sounds(self):
        q, self.queue = self.queue, []
        return q

    def clear_sounds(self):
        self.queue = []


class _View:
    def __init__(self):
        from engine.camera import Camera
        self.camera = Camera()
        self.game_state = _GameState()


def _place(camera, pos, yaw, pitch):
    import glm
    camera.pos = glm.vec3(*pos)
    camera.yaw = yaw
    camera.pitch = pitch


def main():
    sys.path.insert(0, REPO)
    os.chdir(REPO)
    from engine.view_audio import ViewAudio

    view = _View()
    audio = ViewAudio(view)
    sound = _Sound()
    audio._get_sound_instance = lambda name: sound

    rng = np.random.default_rng(1234)
    cases = []
    radii = [None, 0.0, 100.0, 512.0, 900.0, 2000.0, -5.0]
    volumes = [1.0, 0.3, 0.0, 1.5, -0.2, 0.75]
    kinds = [(1.0, 1.0), (0.5, 0.8), (0.0, 1.0), (1.0, 0.25), (1.3, -0.1)]
    for i in range(400):
        pos = [float(x) for x in rng.uniform(-800, 800, 3)]
        yaw = float(rng.uniform(-360, 360))
        pitch = float(rng.uniform(-89, 89))
        radius = radii[i % len(radii)]
        reach = max(radius if radius is not None else 512.0, 50.0)
        offset = rng.uniform(-1.0, 1.0, 3) * reach * 0.7   # mostly in range
        special = i % 25
        if special == 0:
            offset = np.zeros(3)                       # at the listener
        elif special == 1:
            offset = np.array([0.0, float(rng.uniform(-300, 300)), 0.0])  # straight above/below
        elif special == 2:
            offset = np.array([0.00001, 40.0, -0.00002])
        source = [float(p + o) for p, o in zip(pos, offset)]
        volume = volumes[(i // 7) % len(volumes)]
        sound_volume, music_volume = kinds[(i // 3) % len(kinds)]
        music = (i % 4 == 3)
        file = 'assets/music/theme.mp3' if music else 'shoot2.wav'
        global_sound = (i % 11 == 5)
        no_position = (i % 13 == 7)
        looping = (i % 3 == 0)
        request = {'action': 'play', 'file': file, 'volume': volume, 'looping': looping,
                   'entity_id': 1000 + i,
                   'position': None if no_position else source, 'global': global_sound}
        if radius is not None:
            request['radius'] = radius
        _place(view.camera, pos, yaw, pitch)
        audio.sound_volume, audio.music_volume = sound_volume, music_volume
        mix = audio._spatial_sound_mix(request['position'],
                                       request.get('radius', 512.0), global_sound)
        view.game_state.queue = [dict(request)]
        audio._process_sound_queue()
        channel = sound.channels[-1]
        # The first set_volume is apply_mix at the start; a tracked loop is
        # mixed again in the same pass (the re-mix loop).
        case = {
            'listener': pos, 'yaw': yaw, 'pitch': pitch,
            'file': file, 'volume': volume, 'looping': looping,
            'position': request['position'], 'radius': radius, 'global': global_sound,
            'sound_volume': sound_volume, 'music_volume': music_volume,
            'mix': [float(m) for m in mix],
            'set_volume': channel.calls[0],
        }
        if looping:
            moved = [float(s + o) for s, o in zip(source, rng.uniform(-1.0, 1.0, 3) * reach * 0.6)]
            yaw2 = float(rng.uniform(-360, 360))
            pitch2 = float(rng.uniform(-89, 89))
            _place(view.camera, moved, yaw2, pitch2)
            before = len(channel.calls)
            audio._process_sound_queue()
            case['moved'] = {'listener': moved, 'yaw': yaw2, 'pitch': pitch2,
                             'set_volume': channel.calls[before]}
        audio.stop_all_sounds()
        cases.append(case)

    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, 'spatial.json')
    with open(path, 'w') as f:
        json.dump({'source': 'engine/view_audio.py _process_sound_queue / _spatial_sound_mix',
                   'cases': cases}, f, indent=1)
    print(f'{len(cases)} cases -> {os.path.relpath(path, REPO)}')


def _native_rate(path):
    """The file's own sample rate: the WAV header, or the first MPEG audio
    frame's header (past an ID3v2 tag)."""
    data = open(path, 'rb').read()
    if data[:4] == b'RIFF':
        import wave
        with wave.open(path) as w:
            return w.getframerate()
    i = 0
    if data[:3] == b'ID3':
        size = ((data[6] & 0x7f) << 21) | ((data[7] & 0x7f) << 14) | ((data[8] & 0x7f) << 7) | (data[9] & 0x7f)
        i = 10 + size
    while i + 4 <= len(data):
        if data[i] == 0xFF and (data[i + 1] & 0xE0) == 0xE0:
            version = (data[i + 1] >> 3) & 3          # 3: MPEG 1, 2: MPEG 2, 0: MPEG 2.5
            index = (data[i + 2] >> 2) & 3
            if version != 1 and index != 3:
                base = (44100, 48000, 32000)[index]
                return {3: base, 2: base // 2, 0: base // 4}[version]
        i += 1
    raise ValueError(path)


def _summary(a, block):
    a = a.astype(np.float64) / 32768.0
    return {
        'frames': int(len(a)),
        'peak': np.abs(a).max(axis=0).tolist(),
        'rms': np.sqrt(np.mean(a ** 2, axis=0)).tolist(),
        'block_rms': [np.sqrt(np.mean(a[i:i + block] ** 2, axis=0)).tolist()
                      for i in range(0, len(a) - block + 1, block)],
    }


def decoded():
    """Each sound decoded by pygame twice: at the game's 44.1 kHz, and at
    the file's own rate (no resampling: the decoder alone)."""
    os.environ.setdefault('SDL_AUDIODRIVER', 'dummy')
    import pygame
    import pygame.sndarray
    folder = os.path.join(REPO, 'assets', 'sounds')
    names = sorted(n for n in os.listdir(folder) if n.lower().endswith(('.wav', '.mp3')))
    sounds = {}
    rates = {n: _native_rate(os.path.join(folder, n)) for n in names}
    for rate in sorted(set(rates.values()) | {44100}):
        pygame.mixer.init(frequency=rate, size=-16, channels=2, buffer=512)
        for name in names:
            if rate == 44100 or rates[name] == rate:
                a = pygame.sndarray.array(pygame.mixer.Sound(os.path.join(folder, name)))
                entry = sounds.setdefault(name, {'rate': rates[name]})
                if rate == 44100:
                    entry['mixed'] = _summary(a, 4410)
                if rates[name] == rate:
                    entry['native'] = _summary(a, rate // 10)
        pygame.mixer.quit()
    path = os.path.join(OUT, 'decode.json')
    with open(path, 'w') as f:
        json.dump({'source': 'pygame.mixer.Sound, 16-bit stereo, at 44100 Hz (mixed) '
                             'and at the file\'s own rate (native)',
                   'sounds': sounds}, f, indent=1)
    print(f'{len(sounds)} sounds -> {os.path.relpath(path, REPO)}')


#: name: (sample rate, ffmpeg's channel layout, each channel's tone in Hz)
TONES = {'mono': (44100, 'mono', [440]),
         'stereo': (44100, 'stereo', [440, 660]),
         'slow': (22050, 'mono', [330]),
         'six': (44100, '5.1', [440, 660, 550, 60, 770, 880])}


def ogg():
    import subprocess
    os.environ.setdefault('SDL_AUDIODRIVER', 'dummy')
    import io
    import pygame
    import pygame.sndarray
    folder = os.path.join(OUT, 'ogg')
    os.makedirs(folder, exist_ok=True)
    files = {}
    for serial, (name, (rate, layout, tones)) in enumerate(TONES.items(), 1):
        path = os.path.join(folder, name + '.ogg')
        if not os.path.exists(path):
            waves = '|'.join(f'0.5*sin(2*PI*{hz}*t)' for hz in tones)
            subprocess.run(['ffmpeg', '-v', 'error', '-f', 'lavfi', '-i',
                            f'aevalsrc={waves}:s={rate}:c={layout}:d=0.5', '-c:a', 'libvorbis',
                            '-q:a', '1', '-page_duration', '50000', '-serial_offset', str(serial),
                            '-bitexact', path], check=True)
        with open(path, 'rb') as f:
            files[name] = f.read()
    mono, stereo = files['mono'], files['stereo']
    files['mono+stereo'] = mono + stereo
    files['mono+slow'] = mono + files['slow']
    files['mono+mono'] = mono + mono
    files['stereo cut'] = stereo[:len(stereo) * 3 // 4]
    damaged = bytearray(stereo)
    damaged[len(stereo) * 3 // 4] ^= 0xFF
    files['stereo damaged'] = bytes(damaged)
    pygame.mixer.init(frequency=44100, size=-16, channels=2, buffer=512)
    sounds = {name: _summary(pygame.sndarray.array(pygame.mixer.Sound(io.BytesIO(data))), 4410)
              for name, data in files.items()}
    pygame.mixer.quit()
    with open(os.path.join(OUT, 'ogg.json'), 'w') as f:
        json.dump({'source': 'pygame.mixer.Sound, 16-bit stereo, at 44100 Hz', 'sounds': sounds}, f, indent=1)
    print(f'{len(sounds)} ogg sounds')


if __name__ == '__main__':
    main()
    decoded()
    ogg()
