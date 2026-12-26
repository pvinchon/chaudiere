import os
import pty
import sys


def read(terminal):
    data = os.read(terminal, 1024)
    if not data:
        raise OSError
    return data


sys.exit(os.waitstatus_to_exitcode(pty.spawn(sys.argv[1:], read)))
