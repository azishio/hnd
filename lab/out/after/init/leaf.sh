#!/bin/sh
set -eu
rm -f /run/hnd-ready
ip link add br0 type bridge vlan_filtering 1 vlan_default_pvid 0 stp_state 0
ip link set dev br0 up
ip link set dev eth1 master br0
bridge vlan add dev eth1 vid 10 pvid untagged
ip link set dev eth1 up
ip link set dev eth2 master br0
bridge vlan add dev eth2 vid 10 pvid untagged
ip link set dev eth2 up
ip link set dev eth3 master br0
bridge vlan add dev eth3 vid 10 pvid untagged
ip link set dev eth3 up
touch /run/hnd-ready
