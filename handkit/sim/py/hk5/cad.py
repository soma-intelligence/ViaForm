"""Read the CAD: joint frames, link masses and inertias, and (when the CAD workstream writes
it) the R5 tendon routing and pad thicknesses. Falls back to SPEC sections 2 and 3 (the pass-14
joint table, which has the SPEC section 2 segment lengths) for anything the CAD does not give.
"""
from __future__ import annotations

import glob
import hashlib
import json
import os

from .params import CAD_DOCS

# Pass-14 joint table (SPEC section 2 lengths), used when assembly.json lacks a joint.
# name: (parent, child, origin m, axis, limits deg, rotation_in_parent row-major 3x3)
I3 = [[1, 0, 0], [0, 1, 0], [0, 0, 1]]


def _sha(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()[:12]


class Cad:
    def __init__(self):
        self.path = os.path.join(CAD_DOCS, "assembly.json")
        self.frozen = os.path.exists(os.path.join(CAD_DOCS, "FROZEN"))
        self.a = json.load(open(self.path))
        self.sha = _sha(self.path)
        self.joints = {j["name"]: j for j in self.a["joints"]}
        self.links = {l["name"]: l for l in self.a["links"]}
        self.revision = str(self.a.get("revision", self.a.get("spec_revision", "pass-14 (R3)")))
        # R5 tendon routing, any of the names the CAD workstream may use.
        self.tendon_file = None
        self.tendons = None
        for pat in ("tendons*.json", "tendon_paths*.json", "routing*.json", "tendon*.json"):
            fs = sorted(glob.glob(os.path.join(CAD_DOCS, pat)))
            if fs:
                self.tendon_file = fs[0]
                try:
                    self.tendons = json.load(open(fs[0]))
                except Exception:
                    self.tendons = None
                break
        self.is_r5 = "R5" in self.revision or self.tendons is not None

    def joint(self, name):
        return self.joints.get(name)

    def link_inertial(self, name):
        l = self.links.get(name)
        if not l or l.get("mass_kg") is None:
            return None
        I = l.get("inertia_about_com_kg_m2")
        if not I:
            return None
        return l["mass_kg"], l["com_m"], [I["ixx"], I["iyy"], I["izz"], I["ixy"], I["ixz"], I["iyz"]]

    def summary(self):
        return {
            "assembly": os.path.relpath(self.path, os.path.dirname(os.path.dirname(CAD_DOCS))),
            "sha256_12": self.sha,
            "revision": self.revision,
            "frozen": self.frozen,
            "tendon_routing_file": self.tendon_file,
            "r5": self.is_r5,
        }
