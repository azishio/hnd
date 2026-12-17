package hierarchy

topology: {
  "version": "0.5",
  "templates": {
    "rack": {
      "networks": {
        "lan": {
          "layer": "l2", "technology": "ethernet",
          "vlans": {"mgmt": {"vid": 120}},
          "nodes": {"leaf": {"ports": {"eth2": {"sw": {"trunk": {"tagged": ["mgmt"], "native": null}}}}}}
        }
      },
      "exports": {
        "up": {
          "network": "lan", "endpoint": "leaf.eth2",
          "services": {"control": {"vlan": "mgmt"}},
          "contract": {"trunk": {"tagged": [120], "native": null}, "services": {"control": {"vid": 120}}}
        }
      }
    }
  },
  "root": {
    "modules": {
      "areaA": {"body": {
        "modules": {"rack": {"template": "rack"}},
        "networks": {"lan": {"layer": "l2", "technology": "ethernet"}},
        "exports": {
          "uplink": {
            "network": "lan", "endpoint": "@rack.up",
            "services": {"management": {"service": "control"}},
            "contract": {"trunk": {"tagged": [120], "native": null}, "services": {"management": {"vid": 120}}}
          }
        }
      }},
      "areaB": {"body": {
        "modules": {"rack": {"template": "rack"}},
        "networks": {"lan": {"layer": "l2", "technology": "ethernet"}},
        "exports": {
          "uplink": {
            "network": "lan", "endpoint": "@rack.up",
            "services": {"admin": {"service": "control"}},
            "contract": {"trunk": {"tagged": [120], "native": null}, "services": {"admin": {"vid": 120}}}
          }
        }
      }}
    },
    "networks": {
      "fabric": {
        "layer": "l2", "technology": "ethernet",
        "links": {
          "interArea": {
            "from": "@areaA.uplink", "to": "@areaB.uplink", "direction": "both",
            "services": {"mgmt": {"from": "management", "to": "admin"}}
          }
        }
      }
    }
  }
}
