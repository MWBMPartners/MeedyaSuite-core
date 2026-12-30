# Timing fixtures (slice 7 fixes, issue #169)

Each `.hex` file holds only the `ftyp` and `moov` boxes of a file made with
**FFmpeg 9.1** (macOS, 29 December 2026), as hex text. The tests read the hex
and never run FFmpeg. All commands start `ffmpeg -fflags +bitexact`.

- `a`: `-f lavfi -i testsrc2=size=64x64:rate=25 -t 1 -c:v libx264 -g 10 -bf 2 -threads 1 -pix_fmt yuv420p -flags:v +bitexact -map_metadata -1 a.mp4` (25 fps, B-frames, edit list starts at 2/25)
- `b`: the same with `rate=24000/1001` and `-video_track_timescale 24000`
- `c`: `-ss 0.6 -i a.mp4 -c copy -map_metadata -1 c.mp4` (a real trim)
- `d`: `-i a.mp4 -c copy -map_metadata -1 -movflags frag_keyframe+empty_moov+delay_moov d.mp4` (fragmented)
