# 45 型の検算表

各行に同じ要件を適用する。正常例と変更例は合格、矛盾例は違反、対象欄の省略は未判定となる。全例でレコードの構造は有効。表は単一フィールドに対する要件例で、機能全体の対応状況は README.md を参照。

|型・検算 ID|対象の spec 欄|固定要件|正常例|変更例|矛盾例|情報不足|
|---|---|---|---|---|---|---|
|responsibility|owner|許可値 ["campus", "operations"]|"campus"|"operations"|"unassigned"|欄を省略|
|topology|supports|必須要素 "cabling/#line1"|["cabling/#line1"]|["cabling/#line1", "cabling/#line2"]|["cabling/#line2"]|欄を省略|
|equipment|powerFeeds|最小件数 2|["feedA", "feedB"]|["feedA", "feedC"]|["feedA"]|欄を省略|
|cable|mtu|最小値 9000|9100|9200|1500|欄を省略|
|resource|source|許可値 ["inventory-01", "inventory-02"]|"inventory-01"|"inventory-02"|"guess"|欄を省略|
|aggregation|mlagPair|最小件数 2|["sw1", "sw2"]|["sw1", "sw3"]|["sw1"]|欄を省略|
|failure-domain|disjointBy|必須要素 "duct"|["duct"]|["duct", "power"]|["power"]|欄を省略|
|vlan|accessPorts|必須要素 "leaf.eth1"|["leaf.eth1", "leaf.eth2"]|["leaf.eth1"]|["leaf.eth2"]|欄を省略|
|tag-rewrite|mtu|最小値 1526|1526|1600|1518|欄を省略|
|stp|priority|最大値 8192|4096|8192|32768|欄を省略|
|ip-interface|mtu|最小値 1500|1500|9000|1280|欄を省略|
|ipam|exclusions|必須要素 "192.0.2.12"|["192.0.2.12"]|["192.0.2.12", "192.0.2.13"]|[]|欄を省略|
|source-guard|exceptions|最大件数 1|["dhcp"]|[]|["dhcp", "dns"]|欄を省略|
|first-hop-security|limit|最大値 4|3|4|32|欄を省略|
|attachment|validSeconds|最大値 3600|3600|1800|7200|欄を省略|
|aaa|reauthSeconds|最大値 3600|3600|900|86400|欄を省略|
|authorization|egressVlanName|許可値 ["STAFF", "OFFICE"]|"STAFF"|"OFFICE"|"GUEST"|欄を省略|
|wlan|cipher|許可値 ["ccmp", "gcmp"]|"ccmp"|"gcmp"|"tkip"|欄を省略|
|radio|widthMHz|最大値 40|40|20|160|欄を省略|
|static-and-pbr|preference|最大値 20|10|15|200|欄を省略|
|igp|cost|最大値 100|10|50|200|欄を省略|
|bgp-session|vrf|許可値 ["blue", "blue-migration"]|"blue"|"blue-migration"|"guest"|欄を省略|
|bgp-options|maxPrefixes|最大値 300|200|250|10000|欄を省略|
|route-policy|toProtocol|許可値 ["bgp", "ospf"]|"bgp"|"ospf"|"rip"|欄を省略|
|gateway-ha|group|許可値 [10, 20]|10|20|30|欄を省略|
|multicast|protocols|必須要素 "igmp"|["igmp", "pim-sm"]|["igmp"]|["pim-sm"]|欄を省略|
|wan|speedBps|最小値 1000000000|1000000000|10000000000|100000000|欄を省略|
|vpn-route|siteRole|許可値 ["spoke", "branch"]|"spoke"|"branch"|"hub"|欄を省略|
|tunnel|mtu|最小値 1380|1400|1450|1200|欄を省略|
|path-selection|maxLossPct|最大値 2|1|2|10|欄を省略|
|evpn|l2Vni|許可値 [5001, 5002]|5001|5002|9000|欄を省略|
|cloud|subnets|必須要素 "netA"|["netA"]|["netA", "netB"]|["netB"]|欄を省略|
|workload|policies|必須要素 "ingress-web"|["ingress-web"]|["ingress-web", "egress-web"]|[]|欄を省略|
|acl|sourceZone|許可値 ["inside", "staff"]|"inside"|"staff"|"outside"|欄を省略|
|firewall|returnPolicy|許可値 ["established", "established-related"]|"established"|"established-related"|"allow-all"|欄を省略|
|nat|pool|許可値 ["dmz", "dmz2"]|"dmz"|"dmz2"|"inside"|欄を省略|
|service-chain|reverseHops|必須要素 "fw"|["proxy", "fw"]|["proxy", "waf", "fw"]|["proxy"]|欄を省略|
|remote-access|routes|最大件数 1|["198.51.100.0/24"]|[]|["198.51.100.0/24", "0.0.0.0/0"]|欄を省略|
|proxy|tlsMode|許可値 ["reencrypt", "passthrough"]|"reencrypt"|"passthrough"|"off"|欄を省略|
|ddi|relay|許可値 ["gw1", "gw2"]|"gw1"|"gw2"|"guest-gw"|欄を省略|
|device-management|roles|必須要素 "netops"|["netops"]|["netops", "audit"]|["audit"]|欄を省略|
|bootstrap|requires|必須要素 "dns"|["dns", "pki"]|["dns", "pki", "ntp-ref"]|["pki"]|欄を省略|
|telemetry|periodMs|最大値 10000|10000|5000|60000|欄を省略|
|qos|shapeBps|最小値 100000000|100000000|110000000|10000000|欄を省略|
|lifecycle|origin|許可値 ["lab", "staging"]|"lab"|"staging"|"unverified"|欄を省略|
