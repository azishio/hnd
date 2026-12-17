package lab

topology: {
  "version": "0.5",
  "networks": {
    "lan": {
      "layer": "l2",
      "technology": "ethernet",
      "vlans": {"staff": {"vid": 10}, "guest": {"vid": 20}},
      "nodes": {
        "leaf": {
          "ports": {
            "eth1": {"sw": {"access": "staff"}},
            "eth2": {"sw": {"access": "staff"}},
            "eth3": {"sw": {"access": "guest"}}
          }
        },
        "h1": {"ports": {"eth1": {}}},
        "h2": {"ports": {"eth1": {}}},
        "h3": {"ports": {"eth1": {}}}
      },
      "links": {
        "l1": {"from": "leaf.eth1", "to": "h1.eth1", "direction": "both"},
        "l2": {"from": "leaf.eth2", "to": "h2.eth1", "direction": "both"},
        "l3": {"from": "leaf.eth3", "to": "h3.eth1", "direction": "both"}
      }
    }
  },
  "profiles": {
    "lab": {
      "hosts": {
        "h1": {"address": "192.0.2.11/24"},
        "h2": {"address": "192.0.2.12/24"},
        "h3": {"address": "192.0.2.13/24"}
      }
    }
  }
}
