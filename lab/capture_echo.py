"""Linux 専用。隔離した leaf の入力・宛先ポートで今回の Echo Request だけを数える。"""
import json
import select
import socket
import struct
import sys
import time


def matches(frame, src, dst, ident):
    if len(frame) < 42 or frame[12:14] != b'\x08\x00' or frame[14] >> 4 != 4:
        return False
    ihl = 4 * (frame[14] & 15)
    start = 14 + ihl
    if ihl < 20 or len(frame) < start + 8 or frame[23] != 1:
        return False
    if int.from_bytes(frame[20:22], "big") & 0x3fff:
        return False
    return (frame[26:34] == src + dst and frame[start:start+2] == b'\x08\x00'
            and frame[start+4:start+8] == struct.pack('!HH', ident, 1))


def main(in_port, out_port, src, dst, ident):
    filters = socket.inet_aton(src), socket.inet_aton(dst), int(ident)
    sockets = []
    counts = [0, 0]
    for port in (in_port, out_port):
        s = socket.socket(socket.AF_PACKET, socket.SOCK_RAW, socket.htons(3))
        s.bind((port, 0))
        sockets.append(s)
    print("READY", flush=True)
    stop = False
    deadline = time.monotonic() + 25
    while time.monotonic() < deadline:
        monitors = sockets if stop else [*sockets, sys.stdin]
        for fd in select.select(monitors, [], [], 0.05)[0]:
            if fd is sys.stdin:
                if fd.readline().strip() != "DONE":
                    raise RuntimeError("interrupted capture")
                stop = True
                deadline = time.monotonic() + 0.3
                continue
            i = sockets.index(fd)
            packet, address = fd.recvfrom(65536)
            outgoing = address[2] == socket.PACKET_OUTGOING
            if outgoing == bool(i) and matches(packet, *filters):
                counts[i] += 1
    if not stop:
        raise RuntimeError("capture timed out")
    for s in sockets:
        # Linux AF_PACKET, SOL_PACKET / PACKET_STATISTICS.
        _, drops = struct.unpack("=II", s.getsockopt(263, 6, 8))
        if drops or select.select([s], [], [], 0)[0]:
            raise RuntimeError("capture loss or backlog")
        s.close()
    print(json.dumps(counts))


if __name__ == "__main__":
    main(*sys.argv[1:])
