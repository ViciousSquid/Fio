# fio-audio

Plays the sounds the simulation asks for: reads the files, places each sound relative to the listener, mixes them and
hands the result to the audio device. Without a device it stays silent and keeps trying.

## Modules in `src/`

- `decode.rs`: turns a WAV, MP3 or Ogg file into stereo samples at the mixer's rate.
- `lib.rs`: lists the modules and explains how they fit together.
- `library.rs`: the decoded sounds, found by name, and the names that were not found.
- `mixer.rs`: adds up everything that is playing, on the device's thread.
- `ogg.rs`: reads Ogg Vorbis files, checking what a file claims before decoding it.
- `output.rs`: opens the audio device, and opens it again when it is lost.
- `resample.rs`: converts a sound to another sample rate.
- `spatial.rs`: how loud a sound is on each side, by where it is and where the listener looks.
- `view.rs`: takes each frame's sound requests and plays, moves and stops the sounds.
- `wav.rs`: reads WAV files.
