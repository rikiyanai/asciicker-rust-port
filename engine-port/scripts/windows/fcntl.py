"""The part of the Unix module fcntl that the tools of the map editor use, for Windows."""

import msvcrt
import time

LOCK_EX = 2
LOCK_UN = 8


def flock(file, operation):
    """Lock the first byte of the file, as long as it is open, or unlock it."""
    file.seek(0)
    if operation == LOCK_UN:
        msvcrt.locking(file.fileno(), msvcrt.LK_UNLCK, 1)
        return
    if operation != LOCK_EX:
        raise ValueError("only LOCK_EX and LOCK_UN are there")
    while True:
        try:
            msvcrt.locking(file.fileno(), msvcrt.LK_NBLCK, 1)
            return
        except OSError:
            time.sleep(0.1)
