package hierarchy

topology: {
  "version": "0.5",
  "templates": {
    "rack": {
      "networks": {
        "lan": {
          "layer": "l2", "technology": "ethernet",
          "vlans": {"staff": {"vid": 10}, "guest": {"vid": 20}},
          "nodes": {
            "leaf": {"ports": {
              "eth1": {"sw": {"access": "staff"}},
              "eth2": {"sw": {"access": "guest"}},
              "eth3": {"sw": {"trunk": {"tagged": ["staff"], "native": null}}}
            }},
            "pc": {"ports": {"eth0": {}}},
            "visitor": {"ports": {"eth0": {}}}
          },
          "links": {
            "desk": {"from": "leaf.eth1", "to": "pc.eth0", "direction": "both"},
            "room": {"from": "leaf.eth2", "to": "visitor.eth0", "direction": "both"}
          }
        }
      },
      "exports": {
        "up": {
          "network": "lan", "endpoint": "leaf.eth3",
          "services": {"employee": {"vlan": "staff"}},
          "contract": {"trunk": {"tagged": [10], "native": null}, "services": {"employee": {"vid": 10}}}
        }
      }
    },
    "site": {
      "modules": {"rack": {"template": "rack"}},
      "networks": {"lan": {"layer": "l2", "technology": "ethernet"}},
      "exports": {
        "uplink": {
          "network": "lan", "endpoint": "@rack.up",
          "services": {"office": {"service": "employee"}},
          "contract": {"trunk": {"tagged": [10], "native": null}, "services": {"office": {"vid": 10}}}
        }
      }
    }
  },
  "root": {
    "modules": {"tokyo": {"template": "site"}, "osaka": {"template": "site"}},
    "networks": {
      "fabric": {
        "layer": "l2", "technology": "ethernet",
        "links": {
          "wan": {
            "from": "@tokyo.uplink", "to": "@osaka.uplink", "direction": "both",
            "services": {"staff": {"from": "office", "to": "office"}}
          }
        }
      }
    }
  }
}
