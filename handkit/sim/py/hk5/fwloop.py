"""Firmware in the loop: the fw-core R5 driver code for the 12 muscle units (handkit/sim/fwloop,
Rust, calls fw-core without editing it) between the controller and the MuJoCo spools.

The Python controller's per-unit command (x, kp, kd, ff in the MuJoCo spool frame) is sent as
an Impedance setpoint (the R5 bus `Setpoint`), the measured spool excursion and speed go back
as the encoder, and the drive force the firmware's current loop actually produces (mean kt iq
over the 20 PWM periods, through the stage) replaces the ideal motor force for the next 1 ms.

Frames: the firmware counts tendon excursion from its homed zero (0 .. spool_max). The MuJoCo
slide of each unit is mapped with a per-unit offset fixed at attach: flexors and extensors put
the open-hand position at `FLEX_MARGIN` above the firmware zero; the antagonist wrist and
pronation loops put the neutral pose at the middle of the firmware range.
"""
from __future__ import annotations

import os
import struct
import subprocess

import numpy as np

from .params import ROOT
from .plant import NU, U, Cmd

BIN = os.path.join(ROOT, "target", "hk-sim-fw", "release", "handkit-fwloop")
FLEX_MARGIN = 0.001
LOOPS = ("WFX", "WDV", "PRO")


class FwHand:
    def __init__(self):
        if not os.path.exists(BIN):
            raise FileNotFoundError(f"{BIN}: build handkit/sim/fwloop first (see docs/handkit/sim/README.md)")
        self.proc = None
        self.x_ready = None
        self.log = []

    def _start(self):
        self.close()
        self.proc = subprocess.Popen([BIN], stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0)
        b = self._read(NU * 4)
        self.x_ready = np.array(struct.unpack(f"<{NU}f", b))

    def attach(self, plant, ctl, th):
        """Fresh firmware per episode (boot to Ready, as at power-on)."""
        self._start()
        self.p = plant
        x0 = plant.unit_x().copy()
        # Firmware travel (m): spool_max of fw-core UnitParams times spool_r / ratio, the
        # firmware's own conversion; the middle of it hosts the bidirectional loops.
        self.off = np.zeros(NU)
        for u in U:
            i = U[u]
            if u in LOOPS:
                self.off[i] = x0[i] - 0.5 * self.fw_travel(u)
            else:
                self.off[i] = x0[i] - FLEX_MARGIN
        a = (x0 - self.off).astype("<f4")
        self.proc.stdin.write(a.tobytes())
        self.x_fw0 = np.frombuffer(self._read(NU * 4), dtype="<f4").copy()
        self.log = []

    def _read(self, n):
        b = b""
        while len(b) < n:
            c = self.proc.stdout.read(n - len(b))
            if not c:
                raise RuntimeError("fwloop bridge closed its output")
            b += c
        return b

    @staticmethod
    def fw_travel(u):
        # fw-core r5::UnitParams: FINGER spool_max 7.5, spool_r 8.5 mm; WRIST 4.5, 6 mm; ratio 6.
        return 7.5 * 0.0085 / 6.0 if u not in LOOPS else 4.5 * 0.006 / 6.0

    def tick(self, t, cmd: Cmd, contacts):
        p = self.p
        x = p.unit_x()
        v = p.unit_v()
        a = np.zeros((NU, 9), dtype=np.float32)
        a[:, 0] = 2.0  # Mode::Impedance
        a[:, 1] = cmd.x - self.off
        a[:, 2] = 0.0
        a[:, 3] = cmd.kp
        a[:, 4] = cmd.kd
        a[:, 5] = cmd.ff
        a[:, 6] = 0.0
        a[:, 7] = x - self.off
        a[:, 8] = v
        self.proc.stdin.write(a.astype("<f4").tobytes())
        b = self._read(NU * 5 * 4)
        r = np.frombuffer(b, dtype="<f4").reshape(NU, 5)
        f = r[:, 0].astype(float)
        self.log.append((t, r.copy()))
        if len(self.log) > 3000:
            self.log = self.log[-3000:]
        # The firmware's drive force goes to the spools (the plant's motor clamp still
        # applies the strength randomisation and the torque-speed envelope).
        return Cmd(x=np.zeros(NU), kp=np.zeros(NU), kd=np.zeros(NU), ff=f)

    def faults(self):
        if not self.log:
            return 0
        fl = self.log[-1][1][:, 4].astype(int)
        return int(np.sum(((fl // 256) % 16) > 0))

    def close(self):
        if self.proc is not None:
            try:
                self.proc.stdin.close()
                self.proc.wait(timeout=2)
            except Exception:
                self.proc.kill()
            self.proc = None
