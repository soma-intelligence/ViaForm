# AI agents in CAD and EDA: state of the art, late 2025 to late 2026

Date: 2026-11-27. Scope: what ViaForm's agent manager (VIAFORM-SPEC 8.3, loop 9.4) should match or
beat. Method: web search on vendor pages, trade press and arXiv. Vendor numbers are vendor claims.
Items marked **(unverified)** rest on one secondary source or on conflicting dates.

---

## 1. Landscape

| Capability | Who leads | How it works (1 line) | Maturity |
|---|---|---|---|
| Conversational CAD agent writing code-CAD | Zoo (Zookeeper in Design Studio) | Agent writes and runs KCL, checks itself with rendered snapshots plus mass, volume, centre of mass | Shipping (Feb 2026) |
| Copilot inside an existing B-rep modeller | Adam (Onshape, Fusion) | Agent calls the Onshape API and writes FeatureScript; focuses on editing and cleaning feature trees | Open beta |
| Text to editable B-rep from a foundation model | Autodesk neural CAD for geometry (Fusion) | Generative model emits CAD objects, not meshes | Research/preview (text-to-geometry not GA as of AU 2026) |
| Auto-sketch constraints, timeline repair | Autodesk AutoConstrain (live), AutoTimeline, AutoAssemble | Learned models infer constraints and history from dumb geometry | AutoConstrain shipping; others preview **(unverified, sources conflict)** |
| Mesh or scan to parametric CAD | Backflip (Fusion add-in, web); CAD-Recode (research) | Model emits extrude and revolve operations, agent loop checks fit and iterates | Shipping (Aug 2026) / research |
| Help and command-finding assistant | Onshape AI Advisor, NX and Solid Edge Copilot, SolidWorks Aura, Shapr3D chatbot | RAG over docs, context of current workspace | Shipping |
| Natural language to CAD actions in a commercial modeller | SolidWorks Aura and Leo (3DEXPERIENCE SaaS) | Intent turned into actions on parts, drawings, equations, macros | Beta **(unverified scope)** |
| MCP access to a CAD app | Autodesk Fusion MCP (local), Fusion Data MCP, Fusion Compute MCP; community FreeCAD, Blender, KiCad MCPs | External agent (Claude, Cursor) calls tools or arbitrary Python in the host app | Shipping (official Fusion 2026; community servers vary) |
| Schematic wiring by prompt | Flux Copilot | Agent places and wires parts in the schematic, steerable mid-run | Shipping |
| AI PCB placement and routing | Quilter (physics RL), Flux AI Auto-Layout, Cadence Allegro X AI, DeepPCB | Optimiser or RL proposes full layouts against DRC and SI rules; user accepts or cancels | Shipping (Flux best on 2 to 4 layers, 40 to 100 parts) |
| Code-first board design for AI | JITX (moved DSL to Python, 2025 Q4) | Requirements in code; AI writes and debugs design code; HFSS loop | Shipping |
| Simulation in the loop | Research: FEA-feedback CadQuery agent, Physics-in-the-Loop (IJCAI 2026), COSMO-Agent; JITX + HFSS | Generate, simulate (CalculiX, CAE), revise until constraints pass | Research, early product |
| Benchmarks | Text2CAD-Bench (600 models, 4 levels), CADBench (18k samples, 5 modalities), CAD-Recode (1M sequences) | Score code or sequence output by IoU, Chamfer distance, validity | Research |

Takeaways. (1) The winning pattern in 2026 is an agent that emits *editable operations or code*
and verifies itself with geometry queries and renders, not one-shot mesh generation. (2) Big
vendors ship help chat; real agentic editing is from startups (Zoo, Adam, Flux, Backflip) and via
MCP. (3) CADBench reports models degrade sharply with geometric complexity and rank differently
by metric: expect agents to be good at simple prismatic parts and weak at lofts, sweeps, fillets.

---

## 2. Top 12 capabilities for a 2026 CAD+PCB app, ranked by user value

| # | Capability | Value | ViaForm architecture |
|---|---|---|---|
| 1 | Edit-by-intent on the existing model ("make the wall 2 mm, fillet these edges") | The daily use case; Adam built a company on it | **Helps.** Every action is a schema'd command; edits are undoable and agent-tagged. Risk: face and edge references need stable ids the model can cite from a selection |
| 2 | Self-verification loop (render snapshot + mass, interference, DRC after each step) | Zoo and Backflip both gate output on it; it is what makes agents usable | **Helps** for numeric queries (mass, BOM, sim listed in 8.3). **Gap:** no "render view to image" tool for the model; add one |
| 3 | Plan, preview, approve, revert as one group | Trust; users accept agents only when rollback is total | **Helps strongly.** 9.4 already has plan approval, checkpoints, revert plan group, revision diff |
| 4 | Text or sketch to first part (parametric, editable) | Fast start for enclosures, brackets, plates | **Neutral.** LLMs are trained on code, not on 568 JSON commands. Mitigate with few-shot command scripts, or a thin code layer (Python-like or KCL-like) compiled to commands |
| 5 | Schematic from requirements (parts pick, wiring, decoupling, pull-ups) | Flux proves demand; saves hours per board | **Helps** if pcbcraft commands cover net and symbol ops; needs a parts search query tool |
| 6 | AI placement and routing with DRC and SI in the loop | Highest time saving in PCB (Quilter claims 38.5 h vs 428 h quoted) | **Helps.** Router is an engine, agent orchestrates it; long runs fit the cloud run lifecycle (9.3) and its spend checkpoint |
| 7 | Mesh or scan to parametric CAD | Reverse engineering, repair parts | **Neutral.** Needs a recognition model; output maps cleanly to commands |
| 8 | Simulation-driven iteration ("lighter forearm, stress under 25 MPa") | The ViaForm differentiator: CAD, sim, generative in one project | **Helps strongly.** Sim results are queryable, diffs already show mass and stress (8.3) |
| 9 | Auto-constrain sketches and repair broken timelines | Removes the worst parametric pain | **Neutral.** Engine work, not agent work; expose as commands so agents can call it |
| 10 | MCP and CLI exposure for external agents (Claude Code, Cursor) | Power users and scripts; Fusion made this official in 2026 | **Helps.** Engines already ship MCP servers (44 tools). Hinder: in-app agents and external MCP clients must share the same leases, checkpoints and log |
| 11 | Explain and review ("why did this rebuild fail", "review this board for DFM") | Low risk, high frequency, read-only | **Helps.** Read-only queries suffice; no approval needed |
| 12 | Learned command help (Cmd-K by intent) | What NX, Onshape, Aura ship today | **Helps.** Command schemas plus descriptions are a ready RAG corpus |

Cross-cutting hinder: 568+ tool schemas will not fit a context well. Use tool retrieval (embed
schema descriptions, send the top 20 to 40 per step) and group commands per stage.

---

## 3. UX patterns for AI edits in a parametric tool

| Pattern | What it does | Seen in | ViaForm fit |
|---|---|---|---|
| Plan card before action | Numbered steps, cost, artifacts to touch; approve or edit the plan | Flux steerable agent, Zookeeper chat, coding agents | Already in 9.4; show leases each step will need |
| Ghost geometry | Proposed bodies, traces or parts drawn translucent in agent colour over the committed model | Flux Auto-Layout (watch iterations live, accept or cancel), Fusion generative outcomes | Reuse `applyPreview` and the "preview" material from the generative stage; agent edits stay ghost until the step commits |
| Live follow with interrupt | Watch the agent work, pause or redirect mid-run | Flux "redirect mid-run" | Follow mode plus "Take over" (8.3) matches this |
| Semantic diff, not file diff | "v12 to v13: mass 212 to 168 g, stress 18 to 21 MPa, 3 features changed" plus a side by side or overlay of before and after | Rare in products; spec 8.3 already defines it | Add a geometric overlay (removed red, added green) and a feature-tree diff list |
| Code diff for code-CAD | Show changed lines of the model program | Zoo (KCL is the file) **(diff UI not confirmed in Zoo's launch post)** | If a code layer is added, show it as an expandable detail under the semantic diff |
| Accept per step or per group | Fine control when only part of a plan is good | Coding agents, Flux accept or cancel | Allow "keep up to step N", then revert the rest |
| Grouped undo with attribution | One undo removes the whole agent step; history shows who did what | Spec D-18 (tagged edits) | Timeline entries carry the agent avatar ring; one Cmd-Z per step |
| Checkpoints on irreversible or costly actions | Stop before spend, export, promoting shared revisions | ViaForm D-18 | Keep; also checkpoint any edit that invalidates downstream artifacts (stale propagation 9.2) |
| Self-check evidence | Show the snapshots and measurements the agent used to judge its work | Zookeeper snapshots, Backflip fit checks | Attach images and numbers to each step in the inspector |
| Sandbox branch | Agent works on a revision branch, merge on accept | Onshape branches (manual today) | Spec avoids merges; revision proposal (9.4 "Propose new revision") is the equivalent |

Rule of thumb from the field: the agent may change geometry freely, but nothing leaves the
project (export, order, cloud spend, robot motion) without a human click. ViaForm already encodes
this; the gaps are the visual ones (ghost overlay, geometric diff, render tool for the model).

---

## 4. Sources

| Source | Date | URL |
|---|---|---|
| Zoo, Announcing Zookeeper | 2026-02-05 | https://zoo.dev/blog/announcing-zookeeper |
| Zoo, Zookeeper research page | 2026 | https://zoo.dev/research/zookeeper |
| Zoo, What's new March 2026 (file upload, image to CAD) | 2026-03 | https://zoo.dev/blog/whats-new-mar-2026 |
| Autodesk, upcoming 3D generative foundation models (neural CAD) | 2025-09 | https://adsknews.autodesk.com/en/news/upcoming-3d-generative-ai-foundation-models/ |
| Engineering.com, neural CAD at AU 2025 | 2025-09 | https://www.engineering.com/autodesk-introduces-neural-cad-at-au-2025/ |
| Engineering.com, AU 2026: Autodesk's AI Assistant is evolving | 2026-09-15 (corr. 09-22) | https://www.engineering.com/au-2026-autodesks-ai-assistant-is-evolving/ |
| Autodesk, Introducing the Fusion MCP | 2026 (exact date unverified) | https://www.autodesk.com/products/fusion-360/blog/introducing-the-fusion-mcp-opening-fusion-to-ai-powered-workflows/ |
| Autodesk, Fusion Data MCP Server | 2026 | https://www.autodesk.com/products/fusion-360/blog/introducing-the-autodesk-fusion-data-mcp-server/ |
| Autodesk, Backflip add-in for Fusion | 2026-08 | https://www.autodesk.com/products/fusion-360/blog/backflip-add-in-autodesk-fusion/ |
| Engineering.com, Backflip's back | 2026 | https://www.engineering.com/backflips-back-is-the-mesh-to-cad-ai-real-this-time/ |
| TechCrunch, Adam raises 4.1M | 2025-10-31 | https://techcrunch.com/2025/10/31/yc-alum-adam-raises-4-1m-to-turn-viral-text-to-3d-tool-into-ai-copilot/ |
| Onshape blog, Adam on App Store | 2026 (unverified) | https://onshape.com/en/blog/adam-ai-app-store-cad-co-pilot |
| PTC, Onshape AI Advisor release | 2025-10 | https://www.ptc.com/en/news/2025/ptc-announces-latest-onshape-ai-advisor-release |
| SolidWorks, Meet the AI design companions | 2026-02 | https://blogs.solidworks.com/products/solidworks/meet-the-solidworks-ai-design-companions |
| 3DSwym, Aura (beta) | 2025-11 | https://3dswym.3dexperience.3ds.com/wiki/solidworks-news-info/new-ai-companion-aura-beta_wXE6lvKQRRWkYDTVxfCl8w |
| Siemens, Designcenter NX December 2025 AI | 2025-12 | https://blogs.sw.siemens.com/designcenter/ai-enabled-design-whats-new-in-designcenter-nx-december-2025-release/ |
| Shapr3D, AI approach | 2026 | https://www.shapr3d.com/it/ai-approach |
| Flux, Introducing AI Auto-Layout | 2024-12 | https://www.flux.ai/p/blog/introducing-ai-auto-layout |
| Flux, Spring 2026 updates | 2026 | https://www.flux.ai/p/blog/spring-2026-updates-faster-ai-better-layouts-smarter-sourcing |
| Flux, steerable hardware agent | 2026 | https://www.flux.ai/p/blog/new-steerable-hardware-agent |
| Business Wire, Quilter AI-designed computer | 2025-12-10 | https://www.businesswire.com/news/home/20251210722060/en/ |
| Cadence, Allegro X AI launch | 2023-04-06 | https://www.businesswire.com/news/home/20230406005098/en/Cadence-Introduces-Allegro-X-AI-Accelerating-PCB-Design-with-More-Than-10X-Reduction-in-Turnaround-Time |
| IEEE Spectrum, JITX | n.d. | https://spectrum.ieee.org/startup-jitx-uses-ai-to-automate-complex-circuit-board-design |
| CAD-Recode, ICCV 2025 | 2025 | https://orbilu.uni.lu/bitstream/10993/67036/1/CADRecode_ICCV_2025.pdf |
| Text2CAD-Bench, arXiv 2605.18430 | 2026-05 | https://arxiv.org/abs/2605.18430 |
| CADBench, arXiv 2605.10873 | 2026-05/06 | https://arxiv.org/pdf/2605.10873 |
| FEA as feedback for CAD agents, arXiv 2605.17448 | 2026-05 | https://arxiv.org/pdf/2605.17448 |
| Physics-in-the-Loop, IJCAI 2026 | 2026 | https://www.ijcai.org/proceedings/2026/714 |
| COSMO-Agent, arXiv 2604.05547 | 2026-04 | https://arxiv.org/pdf/2604.05547 |
| CADSmith, arXiv 2603.26512 | 2026-03 | https://arxiv.org/pdf/2603.26512 |
| FreeCAD robust MCP | 2026 | https://github.com/spkane/freecad-addon-robust-mcp-server |

Not covered or not found: Altium AI features, Shapr3D generative modelling (none announced),
Cadence 2025 to 2026 Allegro X AI changes, any build123d-specific agent paper.
