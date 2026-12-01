# Generative design and simulation: product review update

Date: 2026-11-27. Scope: generative design and simulation inside a CAD product, framed for a ViaForm
product review. This file updates `docs/research/sota-generative.md` and `docs/research/sota-simulation.md`
(both 2026-11-22) and does not repeat their method surveys. Those two files are research led (papers,
solvers, Rust crates). This one is market led: what the shipping products do, which features are now
expected, and where ViaForm (local Rust core, SwiftUI Mac and iPad, optional cloud) can stand out.

Tags: **[V]** checked against a vendor or press page in this pass. **[U]** unverified (vendor claim
with no independent check, or a single source). Speed and accuracy figures from vendors are always [U].

---

## 1. Capability map

| Capability | Who leads | How it works (1 line) | Tier |
|---|---|---|---|
| Linear static FEA in the CAD window | SolidWorks Simulation, Fusion, Onshape Simulation | Tet mesh of the B-rep, linear solve, stress and safety factor plot | Table stakes |
| Modal (natural frequencies) | Onshape, Fusion, SolidWorks | Eigen solve on the same mesh, rigid modes flagged [V] | Table stakes |
| Steady thermal and thermal stress | Fusion, SolidWorks, Discovery | Scalar conduction FEM, then thermal strain as a load case | Table stakes |
| Linear buckling | SolidWorks, Fusion, Inspire | Geometric stiffness eigenproblem after a static solve | Table stakes (pro tiers) |
| Topology optimization with manufacturing methods | Fusion Generative, Inspire, NX | Density method (SIMP or level set) plus filters for additive, 2.5/3/5-axis, casting, cutting | Table stakes in pro CAD |
| Interactive GPU simulation while editing | Ansys Discovery | Immersed or voxel GPU solver, seconds per update, coarse then refined | Differentiator |
| Implicit (field) modeling and graded lattices | nTop, LEAP 71 PicoGK, Inspire | Geometry as a signed distance field, TPMS and strut lattices driven by fields | Differentiator |
| Meshless FEA on implicit or messy geometry | Intact Solutions (in nTop, Rhino), Altair SimSolid | Immersed background hex grid, no body-fitted mesh [V] | Differentiator |
| Manufacturing-aware, deterministic generative output as parametric CAD | InfinitForm | GPU solvers plus DFM rules, returns a history-based prismatic part in Fusion, NX, SolidWorks [V] | Differentiator |
| Conjugate heat transfer and CFD in the design tool | Discovery, SimScale, nTop (cloudfluid) | GPU or cloud CFD on simplified geometry, coupled solid conduction, Joule heating [V] | Differentiator |
| Cloud batch of many variants | SimScale, Fusion, Onshape plus SimScale | Browser or API submits parallel runs to a cloud cluster | Differentiator |
| Simulation agent (setup, run, explain) | SimScale Engineering AI, Ansys Discovery Validation Agent | LLM reads intent and CAD, builds the study, runs the solver, writes the report [V] | Differentiator, fast becoming expected |
| Physics-ML surrogates trained on the customer's runs | Siemens Simcenter PhysicsAI, Ansys SimAI, Neural Concept, Navasto | Geometric deep learning on past solver results, sub-second field prediction | Differentiator |
| Desktop surrogate training on a workstation GPU | Ansys SimAI Pro | Same as above, trained and run locally instead of in the cloud [V] | Differentiator |
| Pretrained domain physics models | Luminary SHIFT family, PhysicsX LGM-Aero | Large models trained on tens of thousands of CFD and FEA runs for one product class | Frontier |
| Generative CAD with physics awareness | Neural Concept AI Design Copilot, Autodesk neural CAD (not shipped) | Generate many CAD-ready variants, score each with a surrogate [U] | Frontier |
| Agent-to-agent requirement loops | Nominal plus SimScale | Requirements agent flags the failing spec, sim agent edits geometry and reruns [V] | Frontier |
| Rule-encoded computational engineering | LEAP 71 Noyron | Deterministic code that encodes physics and process rules and emits whole machines [V] | Frontier |
| GPU robot simulation and sim-to-real | NVIDIA Newton 1.0 and Isaac Lab, MuJoCo Warp | Batched rigid and contact dynamics on GPU for RL, then policy transfer to hardware | Frontier for CAD, table stakes in robotics |
| Real-time digital twin | NVIDIA Omniverse blueprints, Siemens Digital Twin Composer | Live sensor data plus reduced-order or surrogate models in a shared USD scene | Frontier for a CAD tool |

## 2. Top 12 capabilities, ranked for ViaForm

Fit key: **Device** runs on Mac and iPad in the local core. **Mac** needs Mac class memory or GPU.
**Cloud** worth offering as an optional run.

1. **Linear static, modal and thermal on the live model** are the price of entry in every CAD tool and the first thing a reviewer will try; ViaForm's voxel multigrid already covers static and modal, thermal is step 1 of the sim plan (Device).
2. **Topology optimization with the full process list** (additive with any overhang angle, 2.5/3/5-axis, casting, plate cutting) is what Fusion sells and what buyers compare against (Device for 1M voxels, Cloud for many outcomes).
3. **Interactive GPU preview while dragging a dimension** is Discovery's whole pitch and suits Metal plus wgpu on Apple silicon better than any cloud tool; coarse grid live, refined grid on release (Device).
4. **A simulation agent that sets up loads, supports and materials from a sentence and explains results** went from pilot to free on every SimScale plan between May and September 2026, so absence will soon read as a gap (Device for the engine, LLM local or remote).
5. **Clean output: smooth mesh, editable bodies, plane snaps** decides whether a generated part is used or thrown away; InfinitForm's pitch is exactly parametric, deterministic output (Device).
6. **Buckling and stress constraints in generative studies** close the main credibility gap for thin drone and robot parts (Device).
7. **Graded lattices and implicit fields** are nTop's moat and the natural partner to ViaForm's voxel grid (Device for preview, Mac for export of large lattices).
8. **Conjugate heat transfer for enclosures and heat sinks** is now shipped in Discovery with Joule heating and is what electronics users ask for; the LBM crate plus thermal solver covers it (Mac, Cloud for fine grids).
9. **Many-variant cloud batches with a results explorer** turn one study into a design space and feed surrogates (Cloud).
10. **Surrogates trained on the user's own runs, on device** mirror SimAI Pro and Simcenter PhysicsAI in Inspire; a small transformer in burn trained overnight on a Mac is a credible open source answer (Mac to train, Device to infer).
11. **Robot and drone dynamics with contact, plus RL export** (URDF and MJCF out, a policy back in) links ViaForm's `sim/` and `kin/` to Newton and MuJoCo users; Onshape already ships URDF export (Device for single runs, Cloud for RL).
12. **Agent-to-agent requirement loops and digital twins** are real demos but not yet products a small team must match; keep the study format scriptable so these can come later (Cloud).

## 3. What changed since the two sota files (2026-11-22)

The sota files are five days old, so little in the research picture moved. What follows is mostly the
2026 commercial picture they did not cover, plus items that change their priorities.

- **Simulation agents shipped and went free.** SimScale opened an enterprise pilot (May 8), released its
  agent to its community (Aug 18), launched it inside Onshape at IMTS (Sep 15), made it free on every plan
  (Sep 29), published an API and a reference architecture with NVIDIA (Nov 12), and showed an agent loop
  with Nominal at Formnext (Nov 19) [1-4]. Ansys 2026 R1 added a Discovery Validation Agent in early
  evaluation [5]. Implication: the G19 study-authoring agent in sota-generative.md (P3) should move up to
  P2, scoped to setup and explanation, with the solver unchanged.
- **Surrogates moved onto the desktop and into CAD.** Ansys SimAI Pro trains and predicts on a
  workstation GPU (2026 R1) [5]. Simcenter Inspire 2026.1 (formerly Altair Inspire) trains PhysicsAI
  models inside the CAD tool from OptiStruct, SimSolid and casting or molding runs [6]; Simcenter
  PhysicsAI became a STAR-CCM+ add-on in May 2026 [U, 6]. sota-simulation.md kept surrogates at P3 as a
  research item; the market now treats per-customer, local surrogates as a product feature. The
  sota-simulation.md verdict (solver stays authoritative, surrogate ranks variants) still holds.
- **Physics-AI startups scaled.** PhysicsX raised a $300M Series C at about $2.4B (June 2026) [7]; its
  free Ai.rplane app on LGM-Aero dates from December 2024 [8]. Neural Concept raised $100M (Dec 2025)
  and launched its AI Design Copilot on 2026-01-07 [9]. Luminary Cloud added SHIFT-CCA, SHIFT-Submarine
  and SHIFT-Pump, built partly on NVIDIA PhysicsNeMo, with on-premise deployment planned [10]. Accuracy
  claims (within 1 percent, under one second) are vendor figures [U].
- **Deterministic generative is a selling point again.** InfinitForm (Parasolid based, GPU solvers,
  DFM for CNC, die casting, molding, extrusion, AM) markets same-input same-output results and native
  parametric history in Fusion, NX and SolidWorks [11]. LEAP 71 licensed Noyron RP to The Exploration
  Company (March 2026) and partnered with Sindan (May 2026) [12]. ViaForm's bit-reproducible results
  are a feature to advertise, not just an engineering property.
- **Discovery broadened its GPU base.** Discovery 2026 R1 runs on AMD Radeon via ROCm and adds conjugate
  heat transfer with Joule heating plus thin-region removal to cut GPU memory [13]. Still no Apple GPU
  support found [U], which leaves the Mac and iPad interactive niche open.
- **Meshless FEA on implicit geometry is shipping.** Intact.Simulation 2.0 for nTop runs structural,
  thermal, modal and thermo-mechanical analysis on native `.implicit` files with an immersed hex grid
  [14]. This validates the voxel and immersed approach both sota files recommend.
- **Robotics simulation consolidated.** MuJoCo Warp was officially released with MuJoCo 3.5.0
  (2026-02-12) [15]. Newton 1.0 reached GA at GTC 2026 (March), with MuJoCo Warp and Kamino solvers,
  a VBD deformable solver, SDF collision and hydroelastic contact, and TRI joining on contact modeling;
  Isaac Lab 3.0 is early access [16]. sota-simulation.md cites the 2025 Newton beta; update the reference.
  Hydroelastic contact in Newton supports the contact upgrade plan in `phys` (step 5).
- **Incumbent CAD adds AI around, not inside, the solver.** Fusion's 2026 updates modernized stress and
  thermal results views and added Auto Timeline (history rebuilt from imported geometry); Autodesk's
  neural CAD model is announced but not confirmed shipped [U, 17]. SolidWorks 2026 AI targets drawings
  and fasteners; Dassault and NVIDIA announced physics-grounded AI at 3DEXPERIENCE World 2026 [18].
  Onshape added modal analysis and thin-walled support, and relies on SimScale for agents [19].
- **NVIDIA positions itself as the CAE platform.** Omniverse blueprints for real-time CAE digital twins
  and virtual wind tunnels list Altair, Ansys, Cadence and Siemens as adopters [20]. None of this runs
  on Apple GPUs, so ViaForm should treat NVIDIA stacks as optional cloud backends only.

Not found in this pass: an Ansys 2026 R2 Discovery release note, a 2026 nTop core release, and a
Navasto 2026 announcement (only an undated Rescale demo of NAVPACK [21]). Treat these as open.

## 4. Sources (accessed 2026-11-27)

1. SimScale, Engineering AI agent open to community, 2026-08-18. https://www.simscale.com/press/engineering-ai-agent-open-to-community/
2. SimScale, launches Engineering AI Agent for Onshape, 2026-09-15. https://www.simscale.com/press/simscale-launches-engineering-ai-agent-for-onshape/ ; What's new autumn 2026, 2026-09-29. https://www.simscale.com/blog/whats-new-simscale-autumn-2026/
3. SimScale, Engineering AI Blueprint launch, 2026-11-12. https://www.simscale.com/press/engineering-ai-blueprint-launch/
4. SimScale, SimScale and Nominal agentic design, 2026-11-19. https://www.simscale.com/press/simscale-nominal-agentic-design/ ; Digital Engineering, enterprise agents waitlist, 2026-05. https://www.digitalengineering247.com/article/simscale-makes-available-engineering-ai-agents-for-enterprise-teams
5. Synopsys, Ansys 2026 R1 launch, 2026-03-11. https://news.synopsys.com/2026-03-11-Synopsys-Launches-Ansys-2026-R1-to-Re-Engineer-Engineering-with-Joint-Solutions-and-AI-Powered-Products ; Ansys release highlights. https://ansys.com/products/release-highlights
6. Siemens, Simcenter summer 2026 release, 2026-07. https://news.siemens.com/da-dk/siemens-simcenter-summer-2026/ ; Simcenter PhysicsAI. https://news.siemens.com/sr-rs/siemens-simcenter-physicsai/ ; Altair HyperWorks 2026, 2025-12-08. https://develop3d.com/simulation/hyperworks-ai-update-delivers-simulation-at-scale/
7. Digital Engineering, PhysicsX raises $300M Series C, 2026-06-08. https://www.digitalengineering247.com/article/physicsx-raises-300m-in-series-c-investments-to-advance-physics-ai
8. The Next Web, PhysicsX Ai.rplane, 2024-12-04. https://thenextweb.com/news/physicsx-ai-tool-could-cut-aircraft-design
9. Tech.eu, Neural Concept raises $100M, 2025-12-18. https://tech.eu/2025/12/18/neural-concept-raises-100m-to-scale-ai-native-engineering/ ; Neural Concept, AI Design Copilot, 2026-01-07. https://www.neuralconcept.com/press-release/neural-concept-ai-design-copilot
10. Washington Technology, Luminary Cloud defense models, 2026-01. https://www.washingtontechnology.com/companies/2026/01/luminary-cloud-expands-physics-ai-toolkit-defense-focused-models/410679/ ; Luminary models. https://www.luminarycloud.com/models
11. Develop3D, InfinitForm generative engineering platform, 2026. https://develop3d.com/cad/infinitform-generative-engineering-ai-platform-bridges-design-to-manufacturing-gap/ ; engineering.com, InfinitForm brings determinism back. https://www.engineering.com/infinitform-brings-determinism-back-to-generative-design/
12. The Exploration Company, licenses Noyron RP, 2026-03-24. https://exploration.space/blog/the-exploration-company-licenses-leap-71s-noyron-rp-for-the-design-of-next-generation-rocket-engines ; 3D Printing Industry, LEAP 71 and Sindan, 2026-05. https://3dprintingindustry.com/news/leap-71-and-sindan-are-industrializing-ai-designed-aerospace-251371/
13. Ansys, What's new in Discovery 2026 R1, 2026-03. https://www.ansys.com/de-de/blog/whats-new-ansys-discovery-2026-r1 ; AMD case study. https://www.amd.com/en/resources/case-studies/ansys.html
14. Intact Solutions, Intact.Simulation for nTop. https://intact-solutions.com/intact-simulation-for-ntop/ ; nTop webinar, 2026-08-07. https://www.ntop.com/resources/webinars/ntop-intact-simulation-meshing-free-fea-for-implicit-geometry/
15. MuJoCo changelog 3.7.0 (lists 3.5.0 of 2026-02-12). https://mujoco.readthedocs.io/en/3.7.0/changelog.html ; https://github.com/google-deepmind/mujoco_warp
16. NVIDIA developer blog, Newton adds contact-rich manipulation, 2026-03. https://developer.nvidia.com/blog/newton-adds-contact-rich-manipulation-and-locomotion-capabilities-for-industrial-robotics ; Dataconomy, Newton 1.0, 2026-03-17. https://dataconomy.com/2026/03/17/nvidia-launches-newton-1-0-physics-engine-for-industrial-robot-training/
17. Autodesk, October 2026 Fusion update. https://autodesk.com/products/fusion-360/blog/october-2026-major-product-update-whats-new ; engineering.com, AU 2026 AI Assistant. https://www.engineering.com/au-2026-autodesks-ai-assistant-is-evolving/
18. Dassault Systemes, SOLIDWORKS 2026 announcement. https://www.3ds.com/newsroom/media-alerts/dassault-systemes-announces-solidworks-2026-ai-powered-design-and-collaboration-generative-economy ; SIMULIA latest release. https://www.3ds.com/products/simulia/3dexperience-simulia/latest-release
19. Onshape, modal analysis and hole features. https://www.onshape.com/en/resource-center/what-is-new/modal-analysis-fit-class-tolerances-hole-features ; engineering.com, Onshape gets SimScale agent. https://www.engineering.com/multiphysics-gets-mcp-server-and-onshape-gets-simscale-agent/
20. NVIDIA, CAE solutions and Omniverse blueprint. https://nvidia.com/en-us/design-visualization/solutions/engineering-simulation ; Siemens at GTC 2026. https://resources.sw.siemens.com/en-US/gtc-california-26/
21. Rescale, AI physics end-to-end workflow demo (NAVASTO NAVPACK), undated. https://rescale.com/?p=82067
