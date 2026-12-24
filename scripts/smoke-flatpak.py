"""Play a file for a moment with the Flatpak's own libmpv. smoke-flatpak.sh runs this inside the sandbox."""
import ctypes
import sys
import time

mpv = ctypes.CDLL("libmpv.so.2")
mpv.mpv_create.restype = ctypes.c_void_p
mpv.mpv_initialize.argtypes = [ctypes.c_void_p]
mpv.mpv_set_option_string.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_char_p]
mpv.mpv_command.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_char_p)]
mpv.mpv_wait_event.argtypes = [ctypes.c_void_p, ctypes.c_double]
mpv.mpv_wait_event.restype = ctypes.c_void_p
mpv.mpv_get_property_string.argtypes = [ctypes.c_void_p, ctypes.c_char_p]
mpv.mpv_get_property_string.restype = ctypes.c_char_p

handle = mpv.mpv_create()
if not handle:
    sys.exit("mpv_create failed")
for name, value in {"vo": "null", "ao": "null"}.items():
    mpv.mpv_set_option_string(handle, name.encode(), value.encode())
if mpv.mpv_initialize(handle) < 0:
    sys.exit("mpv_initialize failed")


def prop(name: str) -> str:
    return (mpv.mpv_get_property_string(handle, name.encode()) or b"").decode()


mpv.mpv_command(handle, (ctypes.c_char_p * 3)(b"loadfile", sys.argv[1].encode(), None))
deadline = time.monotonic() + 30
while time.monotonic() < deadline:
    mpv.mpv_wait_event(handle, 0.2)
    if float(prop("time-pos") or 0) >= 1 and prop("video-codec") and prop("audio-codec-name"):
        print(f"OK: {prop('mpv-version')} with FFmpeg {prop('ffmpeg-version')} plays", prop("video-codec"), "and", prop("audio-codec-name"))
        sys.exit(0)
sys.exit(f"no playback after 30 s: time-pos={prop('time-pos')!r} video={prop('video-codec')!r} audio={prop('audio-codec-name')!r}")
