"""A pointer of its own, as hardware, so the desktop trusts it: mouse.py 100,200 click w0.5 300,400 down 500,400 up

`x,y` moves there, `click`, `down` and `up` press the button, `menu` presses the other one, and `w<seconds>` waits. Needs root for /dev/uinput.
"""
import fcntl
import os
import struct
import sys
import time

WIDTH, HEIGHT = 1280, 800
KEY, ABSOLUTE, LEFT, RIGHT = 1, 3, 0x110, 0x111
SET_EVENT, SET_KEY, SET_AXIS, CREATE, DESTROY = 0x40045564, 0x40045565, 0x40045567, 0x5501, 0x5502

device = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
for event in (KEY, ABSOLUTE):
    fcntl.ioctl(device, SET_EVENT, event)
for button in (LEFT, RIGHT):
    fcntl.ioctl(device, SET_KEY, button)
for axis in (0, 1):
    fcntl.ioctl(device, SET_AXIS, axis)
largest = struct.pack("64i", *([WIDTH - 1, HEIGHT - 1] + [0] * 62))
os.write(device, struct.pack("80sHHHHI", b"lazy-worker-mouse", 3, 1, 1, 1, 0) + largest + bytes(4 * 64 * 3))
fcntl.ioctl(device, CREATE, 0)
time.sleep(1.2)  # The desktop needs a moment to notice the new pointer.


def send(kind, code, value):
    os.write(device, struct.pack("llHHi", 0, 0, kind, code, value))


def done(wait=0.012):
    send(0, 0, 0)
    time.sleep(wait)


def press(down):
    send(KEY, LEFT, int(down))
    done(0.06)


at = None
for step in sys.argv[1:]:
    if step == "menu":
        send(KEY, RIGHT, 1)
        done(0.06)
        send(KEY, RIGHT, 0)
        done(0.06)
    elif step == "click":
        press(True)
        press(False)
    elif step in ("down", "up"):
        press(step == "down")
    elif step.startswith("w"):
        time.sleep(float(step[1:]))
    else:
        x, y = map(int, step.split(","))
        steps = 12 if at else 1
        from_x, from_y = at or (x, y)
        for part in range(1, steps + 1):
            send(ABSOLUTE, 0, from_x + (x - from_x) * part // steps)
            send(ABSOLUTE, 1, from_y + (y - from_y) * part // steps)
            done()
        at = (x, y)
time.sleep(0.2)
fcntl.ioctl(device, DESTROY, 0)
