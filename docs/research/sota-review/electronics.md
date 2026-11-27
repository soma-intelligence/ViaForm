# Electronics design (EDA): state of the art, late 2025 to late 2026

Written 2026-11-27 for ViaForm (schematic and board on PCBCraft plus the clean-room `pcb/`
crate, board to 3D link). Scope: schematic, libraries and sourcing, layout, routing, DRC/ERC,
high speed, SI/PI, ECAD-MCAD, manufacturing outputs, version control and collaboration.
"(unverified)" marks a claim seen only in vendor marketing, a secondary blog, or not confirmed
in a primary source during this pass.

## 1. Capability map

| Capability | Who leads | How it works | Tier |
|---|---|---|---|
| Hierarchical schematic, buses, ERC | All (KiCad 10, Altium, OrCAD X, Xpedition) | Sheets plus net labels; ERC checks pin types, drivers, power | Table stakes |
| Design variants (one project, several BOMs) | Altium; KiCad 10 added it (Mar 2026) | Per-variant fitted/not fitted and value overrides on one schematic | Table stakes |
| Graphical DRC rule editor, reusable rule sets | KiCad 10 (graphical editor); Altium 26 (Rule Sets, open beta Sep 2026) | Rules grouped per interface or fab, imported and merged | Table stakes |
| Interactive push and shove routing, diff pairs | Altium, Allegro, Xpedition, KiCad | Router shoves neighbours live, keeps clearance and pair gap | Table stakes |
| Length and phase tuning | Allegro, Xpedition; KiCad 10 revamped its tuner | Serpentines to target length or skew, per net class | Table stakes |
| Zones, thermals, teardrops, stackup editor | All | Polygon fill with clearance; impedance-aware stackup | Table stakes |
| Gerber X2, Excellon, ODB++, IPC-2581, IPC-D-356, P&P, BOM | KiCad 10 CLI has all; Altium, Cadence, Siemens | Writers plus a CLI for CI pipelines | Table stakes |
| Importers from rival formats | KiCad 10 (Allegro, PADS, gEDA new); Fusion (Altium import, Jul 2026); EasyEDA Pro batch converter | Parse foreign binaries into native model | Table stakes |
| Built-in Git in the tool | KiCad 10 (status icons, branch, commit, amend in 10.0.4) | Project manager reads `.git`, runs common actions | Differentiator |
| Cloud workspace, concurrent co-authoring | Altium 365 Develop/Agile Teams (concurrent PCB co-authoring); Xpedition team layout; EasyEDA, Flux (browser) | Server-held design, per-object locking or live merge | Differentiator |
| Live supply chain in the library (price, stock, lifecycle) | Altium (Octopart, BOM Portal); OrCAD Xplore (Nov 2026, DigiKey, Ultra Librarian); EasyEDA (LCSC/JLC) | Part record bound to distributor APIs, refreshed in BOM | Differentiator |
| Live ECAD-MCAD sync | Altium CoDesigner 3.16 (Oct 2026: SolidWorks, Creo, Inventor, Fusion); Siemens IDX; Fusion (one app) | Incremental change packages (outline, parts, keep-outs, holes) accept/reject, no file export | Differentiator |
| Rigid-flex and multi-board system design | Altium, Allegro, Xpedition | Bending zones, layer stacks per region, board to board connectors in one system | Differentiator |
| Integrated SI/PI and DFM in layout | Siemens HyperLynx NG, Cadence Sigrity/Clarity, Altium (basic SI) | Field solver or extracted models run from the layout session | Differentiator |
| Scripting and plugin API | KiCad IPC API (protobuf; exports only from KiCad 11), Fusion Electronics Python API (May 2026), Altium scripts | Out-of-process API so plugins survive releases | Differentiator |
| AI assistant inside the tool (chat, part search, checks) | Flux Copilot agent (10x faster, self-checking, Feb to May 2026); Siemens Fuse EDA AI Agent (Mar 2026); OrCAD Xplore natural-language sourcing; Xpedition 2604 AI support | LLM with tool calls over the design graph and datasheets | Differentiator |
| AI placement and routing (autonomous layout) | Quilter (BGA fanout Jul 2026, custom diff-pair impedance Jun 2026, placement regions Mar 2026); DeepPCB (open KiCad plugin May 2026, "Cooper" agent Jul 2026); Allegro X AI; Zuken CR-8000 2026 (AI placement, mimic router); Flux Auto-Layout | RL or search over many candidate layouts scored by physics and DRC, returned as native files | Frontier |
| Requirements to architecture to schematic | CELUS (agentic planner beta, Oct 2026, exports to Altium, KiCad, Xpedition, Fusion); Flux text-to-board | Agent plans blocks, picks parts and reference circuits, emits schematic plus BOM | Frontier |
| Code-first hardware | atopile (MIT, KiCad layout), tscircuit (React/TS, MIT), JITX (proprietary) | Circuits as typed code with constraints, compiled to netlist and board; diffable, agent-friendly | Frontier |
| AI-driven schematic auto-wiring | Zuken CR-8000 2026 Design Gateway | Wires placed symbols automatically | Frontier |

Notes on the "who leads" column: the Quilter "AI-designed computer that boots" (Jan 2026) is
from Quilter plus secondary blogs (unverified independently). DeepPCB completion rates (median
96.9 %) are self-reported (unverified). JITX "up to 25x faster" is a vendor claim (unverified).
No 2026 Allegro X AI or OrCAD X version notes were found; the latest confirmed is 25.1 (Oct
2025). Siemens' 2026 Xpedition release is named 2604 (Apr 2026).

## 2. Top 15 capabilities for a state of the art 2026 EDA tool (ranked)

1. **Live, bidirectional ECAD-MCAD co-design**: board outline, mounting holes, keep-outs, part
   heights and 3D bodies move both ways as incremental, reviewable changes (IDX-style
   accept/reject), not STEP or IDF round trips; the leaders still sync two separate apps
   (Altium CoDesigner, Siemens IDX), so a single model where the board is a real component
   of the assembly (Fusion's angle, and ViaForm's) is the strongest position available.
2. **Mechanical constraints that drive layout**: enclosure-derived outline, height zones and
   connector positions become DRC rules and placement keep-outs, and a 3D collision check
   against the enclosure runs inside DRC (partly done by Altium and Fusion, nobody does it
   fully live; this is open ground).
3. **Robust interactive router**: push and shove, walkaround, diff pairs, length and skew
   tuning with live meters (KiCad 10 raised the open source bar here).
4. **Rule system that matches real fabs**: net classes, rule sets per interface and per
   manufacturer, graphical editing, fab presets importable (KiCad 10, Altium 26).
5. **Complete, viewer-validated manufacturing outputs**: Gerber X2, Excellon, ODB++,
   IPC-2581, IPC-D-356, pick and place, assembly drawings, all scriptable from a CLI.
6. **Library tied to live supply data**: price, stock, lifecycle and alternates on every part,
   checked at BOM time (OrCAD Xplore, Altium, EasyEDA plus LCSC).
7. **KiCad format interop both ways**: KiCad is the open lingua franca, and KiCad 10 now
   imports Allegro, PADS and gEDA, so reading and writing current KiCad files is the cheapest
   path to users.
8. **AI-assisted autonomous layout as a service, returned as editable native data**: Quilter
   and DeepPCB show placement plus routing of real boards, including BGA fanout; the user keeps
   control and re-runs on change.
9. **AI copilot with tool access to the design graph**: part research, datasheet Q and A,
   design review and fix suggestions, every action through the same command API a human uses
   (Flux, Siemens Fuse, OrCAD Xplore).
10. **Built-in version control with visual diff**: Git in the tool (KiCad 10) plus schematic
    and board diffs, branch and merge per sheet; Altium 365 adds history and release flows.
11. **Collaboration and review**: comments pinned to objects, share links, concurrent editing
    or locking (Altium Agile Teams co-authoring, Xpedition team layout and DFM).
12. **Stackup, impedance and basic SI/PI**: impedance calculator tied to the stackup, return
    path and plane checks; deep SI/PI stays with HyperLynx and Sigrity.
13. **Design variants and reuse blocks**: variants, hierarchical reusable modules, snippets
    with layout (KiCad 10 variants, EasyEDA modular reuse, Altium reuse blocks).
14. **Code and API surface**: a stable out-of-process API plus a text format that agents and
    code-first tools (atopile, tscircuit) can generate and diff.
15. **Rigid-flex and multi-board systems**: per-region stackups and bend areas, several boards
    and their connectors in one assembly; table stakes in enterprise tools, rare in open ones.

## 3. ViaForm takeaways (short)

- The board to 3D link is ViaForm's best lever (rank 1 and 2). Make it two-way: moving a hole
  or connector in 3D should update the board, and enclosure collision should be a DRC rule.
- Close the open PARITY rows that block users: Gerbers opened in a public viewer, KiCad 9/10
  open test, ODB++ or IPC-2581 writer.
- Keep every action on the command facade: that is what AI copilots and autonomous routers
  need, and it is how Flux and Siemens Fuse plug in.
- Interop with Quilter and DeepPCB through KiCad files rather than building an AI router first.

## 4. Sources

- KiCad 10.0.0 release, 2026-03: https://www.kicad.org/blog/2026/03/Version-10.0.0-Released/
- CNX Software on KiCad 10, 2026-03-22: https://www.cnx-software.com/2026/03/22/kicad-10-release-dark-mode-graphical-drc-rule-editor-new-file-importers-and-more/
- KiCad 10.0.4 release (Git additions), 2026-06: https://kicad.org/blog/2026/06/KiCad-10.0.4-Release/
- KiCad 10.0.8 release, 2026-10: https://www.kicad.org/blog/2026/10/KiCad-10.0.8-Release/
- KiCad 10 manual (Git in project tree): https://docs.kicad.org/10.0/en/kicad/kicad.html
- KiCad 10 CLI (ODB++, IPC-2581, STEP export): https://docs.kicad.org/10.0/en/cli/cli.pdf
- KiCad IPC API for add-on developers: https://dev-docs.kicad.org/en/apis-and-binding/ipc-api/for-addon-developers/
- Altium Designer public release notes (26.10.1 2026-09-09, 26.11.1 2026-10-14): https://altium.com/documentation/altium-designer/public-release-notes
- Altium What's New (Rule Sets): https://www.altium.com/altium-designer/whats-new
- New in CoDesigner (3.16.0, 2026-10-22): https://www.altium.com/documentation/altium-codesigner/new
- Altium Agile Teams intro: https://resources.altium.com/p/altium-agile-teams-connected-electronics-design
- Cadence OrCAD X and Allegro X 25.1, 2025-10: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-25-1-is-now-available
- Cadence OrCAD Xplore launch, 2026-11-10: https://www.financialcontent.com/article/bizwire-2026-11-10-cadence-orcad-xplore-design-platform-unifies-design-component-intelligence-and-procurement-to-accelerate-electronics-system-development
- Siemens, what's new in Xpedition 2604, 2026-04-27: https://blogs.sw.siemens.com/electronic-systems-design/2026/04/27/whats-new-in-xpedition-2604/
- Siemens Fuse EDA AI Agent, 2026-03: https://news.siemens.com/en-us/siemens-fuse-eda-ai-agent/
- Siemens and NVIDIA at DAC 2026, 2026-07: https://news.siemens.com/en-us/siemens-nvidia-dac-2026/
- Siemens Xpedition/HyperLynx NG launch, 2024-11-13: https://news.siemens.com/en-gb/siemens-xpedition-hyperlynx-ng/
- Siemens, closing the loop on ECAD-MCAD, 2025-11-17: https://blogs.sw.siemens.com/electronic-systems-design/2025/11/17/closing-the-loop-ecad-mcad-collaboration/
- FOSDEM 2026 IDX talk (with KiCad proof of concept), 2026-02-01: https://fosdem.org/2026/events/attachments/UHBKS8-ecad-mcad-collaboration-idx/slides/267267/20260201-_awxjivw.pdf
- Zuken CR-8000 AI (date not shown, 2026 release): https://allaboutcircuits.com/news/zuken-bakes-ai-into-pcb-design-to-free-up-designer-for-creative-tasks
- Quilter 2026 releases (BGA fanout), 2026-07-08: https://www.accessnewswire.com/newsroom/en/electronics-and-engineering/automated-bga-fanout-headlines-quilters-2026-releases-that-expand-the-c-1188028
- Quilter Project Speedrun, 2026-01: https://www.allaboutcircuits.com/news/for-the-first-time-ai-designs-computerin-less-than-a-week/
- Quilter Series B, 2025-10-07: https://www.businesswire.com/news/home/20251007165399/en/
- Flux spring 2026 updates, 2026-03-13: https://unified.flux.ai/p/blog/spring-2026-updates-faster-ai-better-layouts-smarter-sourcing
- Flux AI Auto-Layout: https://unified.flux.ai/p/blog/introducing-ai-auto-layout
- DeepPCB autorouter benchmark 2026 (vendor): https://deeppcb.ai/pcb-autorouter-benchmark-2026/
- CELUS agentic workflow, 2026-10: https://www.eetasia.com/embeddednews-celus-adds-ai-agent-workflow-for-electronics-design-planning/
- atopile on OnTrack podcast, 2026-06-23: https://podcast.altium.com/e/code-based-pcb-design-with-ai-inside-atopile/
- JITX interview (25x claim), 2026: https://iconnect007.com/article/144168/new-eda-tool-company-embraces-ai-and-code/144165/design
- Autodesk Fusion July 2026 update (Altium import): https://www.autodesk.com/products/fusion-360/blog/july-2026-major-product-update-whats-new/
- Autodesk Fusion October 2026 update (drill and copper views): https://www.autodesk.com/products/fusion-360/blog/top-5-features-october-2026-fusion-update/
- Autodesk Fusion May 2026 update (Electronics Python API): https://www.autodesk.com/products/fusion-360/blog/may-2026-product-update-whats-new/
- EasyEDA Pro release notes (undated entries): https://prodocs.easyeda.com/en/release-note/index
