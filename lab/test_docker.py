"""Docker やネットワークを操作しない構文・測定器テスト。"""
import json
import socket
import struct
import subprocess
import unittest
from unittest.mock import patch

from build import ROOT, IMAGE
import verify
from capture_echo import matches


class Collector(unittest.TestCase):
    def test_icmp_filter(self):
        src, dst = map(socket.inet_aton, ("192.0.2.11", "192.0.2.13"))
        ip = bytes.fromhex("4500001c0000000040010000") + src + dst
        frame = bytes(12) + b"\x08\x00" + ip + struct.pack("!BBHHH", 8, 0, 0, 13, 1)
        self.assertTrue(matches(frame, src, dst, 13))
        for wrong in (frame[:40], frame[:12]+b"\x08\x06"+frame[14:], frame[:34]+bytes(8)):
            self.assertFalse(matches(wrong, src, dst, 13))
        self.assertFalse(matches(frame, src, dst, 14))
        self.assertFalse(matches(frame, dst, src, 13))

    def test_ownership(self):
        mapping = json.loads((ROOT/"out/before/mapping.json").read_text())
        image = "sha256:" + "a" * 64
        def inspect(args):
            if args[0] == "containerlab":
                return "    version: 0.83.0"
            if args[-1] == IMAGE:
                return image
            name = args[-1]
            node = name.split("-")[-1]
            return json.dumps([{
                "Name": "/" + name, "Id": "a" * 64, "Image": image,
                "State": {"Running": True}, "HostConfig": {"NetworkMode": "none"},
                "Config": {"Image": IMAGE, "Labels": {"containerlab": "hnd05-before"}},
                "Mounts": [{"Destination": "/hnd-init.sh", "Type": "bind", "RW": False,
                            "Source": str(ROOT / "out/before/init" / (node+".sh"))}]}])
        with patch("verify.command", side_effect=inspect):
            self.assertEqual(verify.load_targets(mapping)[1], image)
        for bad in ("different-lab", "different-mount", "different-mode"):
            def wrong(args):
                raw = inspect(args)
                return raw.replace({"different-lab": "hnd05-before", "different-mount": "init/leaf.sh",
                                    "different-mode": "none"}[bad], "bad")
            with self.subTest(bad=bad), patch("verify.command", side_effect=wrong), self.assertRaises(ValueError):
                verify.load_targets(mapping)

    def test_command_error_is_not_a_timeout_reply(self):
        with patch("verify.subprocess.run", return_value=subprocess.CompletedProcess([], 1, "", "failed")):
            with self.assertRaises(ValueError):
                verify.run("dummy", "ping", ping=True)

    def test_unexpected_route_stops_capture(self):
        with patch("verify.run", return_value='[{"dev":"eth0"}]'), self.assertRaises(ValueError):
            verify.probe({"h1":"dummy"}, {}, {"h2":"192.0.2.12"}, "h1", "h2")

    def test_incomplete_static_neighbors_are_removed(self):
        def issue(cid, *args):
            calls.append((cid, *args))
            if "add" in args and cid == "h2":
                raise ValueError("neighbor setup failed")
            return "[]" if "-j" in args else "test-kernel"
        calls = []
        ids = {n:n for n in verify.NODES}
        with patch("verify.load_targets", return_value=(ids, "id")), \
             patch("verify.health", return_value=([], ids)), patch("verify.run", side_effect=issue), \
             self.assertRaisesRegex(ValueError, "neighbor setup failed"):
            verify.collect("before", "run-A", "static")
        self.assertEqual(len([c for c in calls if "del" in c and c[0]=="h1"]), 2)


if __name__ == "__main__":
    unittest.main()
