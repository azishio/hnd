"""Tests of the supported input surface. No devices or network required."""
import copy
import itertools
import json
import subprocess
import unittest
import build
import compare


class Compiler(unittest.TestCase):
    def test_rebuild(self):
        for case in build.CASES:
            bundle=build.render(case,build.read(case))
            for path,text in bundle.items():
                actual=build.ROOT/"out"/case/path
                self.assertEqual(actual.read_bytes(), text.encode())
                if path.endswith(".sh"):
                    subprocess.run(["sh","-n",str(actual)], check=True)
            doc=json.loads(bundle["lab.clab.yml"])
            self.assertEqual(doc["name"],"hnd05-"+case)
            self.assertTrue(doc["mgmt"]["skip-when-unused"])
            self.assertEqual(len(doc["topology"]["nodes"]),4)
            self.assertEqual(len(doc["topology"]["links"]),3)
            self.assertTrue(all(v["network-mode"]=="none" for v in doc["topology"]["nodes"].values()))

    def test_invalid(self):
        base=build.read("before")
        for path,value in [("links.l2.from","leaf.eth1"),("links.l3.direction","forward"),
                           ("links.l1.to","h4.eth1"),("vlans.staff.vid",20),("vlans.staff.vid",4095),
                           ("vlans.staff.vid",True),("nodes.leaf.ports.eth1.sw.access","bad"),
                           ("nodes.leaf.ports.eth1.sourceGuard",{})]:
            with self.subTest(path=path,value=value):
                data=copy.deepcopy(base)
                obj=data["networks"]["lan"]
                *keys,last=path.split(".")
                for key in keys:
                    obj=obj[key]
                obj[last]=value
                with self.assertRaises(ValueError):
                    build.render("before",data)

    def test_all_endpoint_orders_and_vlans(self):
        base=build.read("before")
        count=0
        for hosts,vlans,revs in itertools.product(itertools.permutations(build.HOSTS),
                itertools.product(["guest","staff"],repeat=3),itertools.product([0,1],repeat=3)):
            data=copy.deepcopy(base)
            net=data["networks"]["lan"]
            for i,(h,v,r) in enumerate(zip(hosts,vlans,revs),1):
                link=net["links"][f"l{i}"]
                link["to"]=h+".eth1"
                if r:
                    link["to"],link["from"]=link["from"],link["to"]
                net["nodes"]["leaf"]["ports"][f"eth{i}"]["sw"]["access"]=v
            assignments=dict(zip(hosts,vlans))
            model=json.loads(build.render("before",data)["mapping.json"])
            for a,b in compare.PAIRS:
                self.assertEqual(compare.access(model,(a,b)),assignments[a]==assignments[b])
                count+=1
        self.assertEqual(count,2304)
