# Router requests from the HandKit boards

Written 2026-11-27 by the HandKit electronics workstream for the owners of the `viaform-pcb`
crate (`pcb/`). The HandKit work does not edit `pcb/`. Each item is seen on HK-CAP
(`handkit/pcb/src/cap.rs`, one 21 x 21 mm channel tile on six layers) and worked around with
hand copper in `tile_preroute`.

## 1. `route.auto` reports success while airwires remain

After hand copper joined some pads of a net, `route.auto` returned `"failed": []` and
`check.all` still listed one airwire (3V3, R21.1 to U1.54). The pins 53 and 54 of the QFN
formed their own island. The router seems to plan its connections from the netlist pads, not
from the copper islands that exist when it starts.

Request: plan the connections from the islands (as `checks::ratsnest` does), and report every
pair of islands it leaves unjoined in `failed`.

## 2. No plane fan-out for a net on a split inner plane

In4.Cu is a plane layer split into VM and 3V3 polygons (`plane.add` with `points`). The router
never dropped a 3V3 via into the 3V3 polygon to join a far pad; it tried to route 3V3 on the
signal layers and failed. Plane fan-out seems limited to the nets given power flags.

Request: fan out to any plane polygon of the same net when the pad sits over that polygon.

## 3. Short connections first, no rip-up of fixed blockers

In the QFN corner the router routes the short connections first. Once fixed copper (or its
own earlier tracks) blocks a longer connection, extra passes cannot free it: about 10 of 140
connections failed until the whole corner was hand-routed. Same as GAPS (2026-11-27).

Request: rip up and reroute its own tracks when a connection fails (more than 3 rip-ups,
longest-first or congestion-weighted order), and an option to try a failed connection on any
free layer pair before giving up.

## 4. Zones on routed layers

The router does not respect a zone of another net on a layer it routes, so an inner VM plane on
a signal layer needs keepouts (`cap.rs`, `COPPER == 4`). With those keepouts four layers do not
route; six do. Request: treat a filled zone of another net as an obstacle with its clearance.

## 5. Island query

There is no command that lists the copper islands of a net. `handkit-cap tile` with
`HK_ISLANDS=<net>` prints them through `viaform_pcb::checks::islands`. Request: a
`ratsnest.islands` (or similar) command that returns, per net, the pads of each island.
