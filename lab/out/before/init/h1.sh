#!/bin/sh
set -eu
rm -f /run/hnd-ready
ip link set dev eth1 up
ip -4 addr add 192.0.2.11/24 dev eth1
touch /run/hnd-ready
