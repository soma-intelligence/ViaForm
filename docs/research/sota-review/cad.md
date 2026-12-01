# 3D mechanical CAD: state of the art, late 2025 to late 2026

Written 2026-11-27. Scope: what is new or differentiating in mechanical CAD, not basics. UI layout is
covered in `../cad-ui/` (Fusion, Shapr3D, SolidWorks sheets and `gaps.md`) and is not repeated here.
Sources are vendor release notes and trade press; vendor claims were not tested by hand.
`[unverified]` marks items with a single secondary source, conflicting sources, or announced but
not shipped. Autodesk blog pages refused automated fetches (HTTP 403), so Fusion items come from
search snippets of those pages.

## 1. Capability map

Tier: **TS** = table stakes (missing it reads as broken), **D** = differentiator (a few leaders have
it), **F** = frontier (announced, beta, or one vendor).

| Capability | Who leads | How it works | Tier |
|---|---|---|---|
| Sketch DOF readout and under-constrained finder | Fusion (Find Under Constrained, Oct 2026), SolidWorks | Palette lists geometry still free to move, colour shows defined state | TS |
| AI auto-constrain and auto-dimension | Fusion AutoConstrain | Model proposes constraints and dimensions for a partly constrained sketch, user accepts | D |
| Rich end conditions on every sweep feature | Onshape (Revolve up to next, part, vertex, face, Jan 2026), SolidWorks | Same terminator set on extrude, revolve, sweep | TS |
| Sweep twist, scale, orientation | Onshape, Shapr3D 26.0 (Jan 2026) | Law-driven profile transform along the path, editable in history | TS |
| Wrap and emboss on curved faces | Shapr3D 26.30 (Mar 2026), Fusion, SolidWorks | Sketch mapped onto cylinder or cone, then raised or cut | TS |
| Modeled and cosmetic threads | Shapr3D 26.210, Fusion hub thread library (Jul 2026), Onshape | Standard thread table, cosmetic by default, real helix on demand | TS |
| Live transparent feature preview and draggers | Fusion, Shapr3D, FreeCAD 1.1 (Mar 2026) | Ghosted result plus on-canvas handles before commit | TS |
| On-canvas parameter editing that matches history edit | Shapr3D Parameter Cards (Sep 2026, staged rollout) | Same card on create and on re-edit; key fields on canvas, full card on demand | D |
| Direct editing inside a parametric history | Solid Edge synchronous, Fusion, Shapr3D | Push/pull faces recorded as features, no rollback needed | D |
| Robust topological naming | Onshape (query based), FreeCAD 1.0+ mitigation | Faces and edges referenced by stable queries, survive upstream edits | TS |
| Failed-operation highlighting | Plasticity 2026.2 | Region that broke a Boolean, shell or thicken is painted red | D |
| Feature recognition from dumb solids | Fusion AutoTimeline (AU 2026, not shipped), SolidWorks STEP/IGES to native (FD02 beta, Apr 2026) | ML rebuilds an editable feature tree from STEP | F `[unverified ship]` |
| On-demand and conditional configurations | Fusion on-demand configs (Jul 2026), Onshape dynamic suppression (Sep 2026), CSV variable tables | Variants built only when referenced; parts, patterns, mates toggled by rules | D |
| Joint/mate solving with motion | All majors, FreeCAD 1.1 Create Simulation | Joints with limits, drive and animate | TS |
| AI mate inference | Solid Edge 2026 Magnetic Snap Assembly, Fusion AutoAssemble (announced) | Placing a part proposes several mates at once from geometry | F |
| Large-assembly lightweight load and diagnosis | SolidWorks selective loading, LEO Assembly Performance Analysis (FD03, Aug 2026) | Load subsets, rank slow features, auto SpeedPak and cosmetic threads | D |
| Per-parent BOM exclusion for skeletons | Fusion Remove from This Parent (Sep 2026) | Reference parts kept in one assembly but out of its BOM | D |
| Automatic drawings and AI dimensioning | SolidWorks 2026 (AI views, hole callouts, auto dims), Solid Edge 2026 | Views, dimensions and callouts generated, then edited | D |
| Background drawing regeneration | SolidWorks FD03 | Drawings rebuild off the main thread after model edits | D |
| Model-based definition (3D PMI) to STEP AP242 | Onshape MBD (Feb 2026), NX, SolidWorks MBD | Tolerances on the model, filterable PMI panel, AP242 out for CMM | D |
| Lofted sheet metal with flat pattern | Onshape (Jan 2026), Solid Edge, SolidWorks | Loft between two profiles, unfold automatically | TS |
| Synchronous sheet metal edits | Solid Edge 2026 | Wall thickness and etch update in ordered and synchronous modes | D |
| G3 curves and surfaces | Onshape (G3 bridging curve, Nov 2026 surfacing post), Plasticity, Rhino | Curvature-rate continuity on blends and bridges | D |
| Surface analysis suite | Onshape reflection and surface deviation (Jan 2026), Plasticity curvature shader (Oct 2026) | Zebra, reflection, Gaussian/mean curvature, deviation map | TS |
| Persistent surface relationships | Plasticity 2026.2 Studio constraints | Linked curves and surfaces move together (session only, not saved) | F |
| SubD to NURBS hybrid and mesh to NURBS | Rhino 9 hybrid SubD, Plasticity PolySplines (2026.1) | Freeform cage converted to editable B-spline surfaces | D |
| Advanced fillets (setback, variable) | Rhino 9 setback fillets, SolidWorks | Corner blends with setback distances at vertex junctions | D `[Rhino 9 ship date unverified]` |
| Implicit / field modeling and lattices | nTop (nTop 5 kernel, 2024; no 2026 release found) | Bodies as distance fields, robust offsets and lattices, meshing-free FEA | F |
| Integrated CAM with version control | Fusion (3+2 clearing Jul 2026), Onshape CAM Studio (branch and merge toolpaths) | Toolpaths live in the CAD document and follow model edits | D |
| Direct slicer handoff | Shapr3D PrusaSlicer export (26.120, Jul 2026) | One-click send to slicer with units and orientation | TS |
| Current-version native import | Onshape (SW 2026, CATIA 2026x, NX 2512) | Translators kept on the competitors' yearly cadence | TS |
| Robotics export (URDF) | Onshape (URDF with GLB, Sep 2026) | Assembly joints exported as robot description | D |
| Real-time co-editing plus branch/merge | Onshape | Git-like branches on CAD, compare, merge, no check-out | D |
| Custom feature code with diff | Onshape FeatureScript, Feature Studio compare (Sep 2026) | User features in a language, versioned like code | D |
| Natural-language help copilot | NX Design Copilot, Solid Edge copilot, Onshape AI Advisor, Fusion Assistant | Chat answers docs and how-to questions in app | TS |
| Agent that acts in the model | SolidWorks LEO (FD03: macros, selection, instructions) | Prompt produces macros, selections, simplifications for review | D |
| MCP server for external LLMs | Onshape FeatureScript MCP (Labs, Aug 2026), Fusion MCP (beta) | LLM writes and runs CAD code through MCP | F |
| Text-to-CAD as editable code | Zoo Zookeeper (Design Studio 1.1, Jan 2026), AdamCAD | LLM writes a CAD script compiled to B-rep, user iterates | F |
| Similar-part search | Fusion Find Similar (Jul 2026), Onshape AI thumbnail search (Labs) | Shape embedding finds reusable parts | D |
| AI render from model | Fusion Assistant AI Visualization (Apr 2026) | Generative image from viewport plus prompt | F |
| Pencil-first touch modeling | Shapr3D (hover supported; squeeze and barrel roll not, per forum) | Pencil draws, fingers navigate, no modal keyboard | D |
| Touch in browser CAD | Onshape (Jan 2026) | One finger orbit, two pan, pinch zoom, box select | TS |
| Spatial (Vision Pro) review and modeling | Shapr3D | Native visionOS app on Parasolid | F |

## 2. Top 15 for a 2026 state-of-the-art CAD (ranked)

1. **Robust references (topological naming).** Every other parametric feature is worthless if an upstream edit breaks downstream faces; FreeCAD's years of pain prove it.
2. **Fully constrained sketching with DOF feedback and an under-constrained finder.** The sketch is the root of intent; Fusion added a finder in Oct 2026 because users still get lost.
3. **Live preview with on-canvas handles, and the same panel on create and re-edit.** Shapr3D Parameter Cards set the 2026 bar: no second UI for editing history.
4. **Direct edit recorded in history.** Users expect push/pull on imported or tree-built solids without rollback (Solid Edge, Fusion, Shapr3D all do it).
5. **Failure explanation in geometry.** Highlighting the region that broke a Boolean or fillet (Plasticity 2026.2) turns rebuild errors from dead ends into fixes.
6. **Configurations built on demand with rules.** Fusion and Onshape both shipped this in 2026; variants are now a core workflow, not an add-on.
7. **Joints with motion, plus AI mate proposals.** Assemblies are where time goes; Solid Edge already infers several mates per placement.
8. **Drawings that generate and regenerate themselves.** Auto views, dimensions and background rebuild are the main 2026 SolidWorks and Solid Edge pitch.
9. **MBD with STEP AP242 PMI.** Onshape made MBD free on all plans in Feb 2026; drawingless manufacturing is now expected for export.
10. **Surface quality tools: G2/G3 blends and a full analysis suite.** Reflection, curvature and deviation are standard in Onshape and Plasticity; G3 separates consumer-grade from pro.
11. **Integrated CAM and slicer handoff.** Fusion and Onshape keep toolpaths associative to the model; makers expect one-click to a slicer.
12. **Open scripting surface plus an MCP server.** Onshape and Autodesk both opened their kernels to LLMs in 2026; an AI-callable command API is the cheapest route to every AI feature below.
13. **An agent that acts, not just answers.** SolidWorks LEO writes macros and simplifies assemblies; help-only chat is already table stakes.
14. **Feature recognition on import.** Rebuilding history from STEP (SolidWorks beta, Fusion announced) removes the main lock-in to incumbent tools.
15. **Pencil and touch as first-class input.** Shapr3D owns this and still lacks Pencil Pro squeeze and barrel roll, an open gap ViaForm can take on iPad.

Not ranked but watch: real-time co-editing with branch/merge (Onshape), implicit/lattice modeling (nTop), text-to-CAD (Zoo), spatial modeling (Shapr3D on Vision Pro).

## 3. Sources

- Onshape, Jan 30 2026 release (sheet metal loft, reflection, surface deviation, browser touch, 2026 imports): https://www.onshape.com/en/resource-center/what-is-new/lofted-sheet-metal-reflection-surface-analysis-touch-support-browser
- Onshape, Sep 18 2026 release v1.221 (dynamic suppression, Feature Studio compare, URDF GLB, AI thumbnail search): https://www.onshape.com/en/resource-center/what-is-new/dynamic-suppression-assemblies-compare-feature-studios-ai-generated-thumbnail-descriptive-search
- Onshape, revolve end conditions (early 2026): https://www.onshape.com/en/resource-center/what-is-new/link-part-studio-context-assembly-named-positions-adaptive-cutting-cam-studio-end-conditions-revolve
- PTC, Onshape MBD launch, Feb 26 2026: https://www.ptc.com/en/news/2026/ptc-launches-onshape-mbd-capabilites
- Onshape, FeatureScript MCP server (Aug 2026): https://www.onshape.com/en/blog/featurescript-mcp-server-enables-text-code-cad
- Onshape, branch and merge: https://www.onshape.com/en/features/branch-merge-cad ; CAM Studio: https://onshape.com/en/features/cam-studio (4/5-axis status `[unverified]`, docs and marketing disagree)
- Onshape forum, November 2026 surfacing and G3 post (body not read) `[unverified]`: https://forum.onshape.com/categories/recent-improvements
- Autodesk Fusion July 2026 update (on-demand configs, Find Similar, 3+2): https://www.autodesk.com/products/fusion-360/blog/july-2026-major-product-update-whats-new/
- Autodesk Fusion September 2026 update (config speed, Remove from This Parent): https://www.autodesk.com/products/fusion-360/blog/september-2026-major-product-update-whats-new/
- Autodesk Fusion October 2026 update (Find Under Constrained, Auto Timeline): https://autodesk.com/products/fusion-360/blog/october-2026-major-product-update-whats-new
- Autodesk Fusion April 2026 update (Assistant image generation): https://www.autodesk.com/products/fusion-360/blog/april-2026-product-update-whats-new/
- Autodesk, AI workflows (AutoTimeline, AutoAssemble), Sep 2026: https://www.autodesk.com/products/fusion-360/blog/ai-powered-workflows-coming-to-autodesk-fusion/
- Engineering.com, AU 2026 Fusion news ("not in the product yet"): https://www.engineering.com/fusion-news-and-more-from-au-2026/
- Autodesk Research, AutoConstrain: https://www.research.autodesk.com/blog/using-ai-to-power-autoconstrain-in-fusion-automated-sketching
- SolidWorks, AI R2026x FD03, Aug 5 2026: https://blogs.solidworks.com/products/solidworks/whats-new-in-solidworks-ai-r2026x-fd03
- SolidWorks, What's New 2026: https://www.solidworks.com/product/whats-new-2026.md ; FD02 design (Apr 2026): https://blogs.solidworks.com/products/solidworks/whats-new-in-solidworks-design-r2026x-fd02-design-and-modeling/
- Siemens, Designcenter Solid Edge 2026 (Oct 2025): https://news.siemens.com/pl-pl/siemens-designcenter-solid-edge-2026/ ; part and sheet metal: https://blogs.sw.siemens.com/solidedge/new-in-designcenter-solid-edge-2026-part-and-sheet-metal/
- Digital Engineering, NX Design Copilot and immersive design: https://www.digitalengineering247.com/article/siemens-brings-ai-copilot-immersive-design-to-nx (no NX 2026 release notes found `[unverified]`)
- Shapr3D, Parameter Cards, Sep 28 2026: https://www.shapr3d.com/content-library/how-parameter-cards-will-help-you-design-better
- Shapr3D changelog (26.0 to 26.210): https://support.shapr3d.com/hc/en-us/articles/7536511116188-Changelog (fetch refused; dates via Wikipedia table `[partly unverified]`)
- Shapr3D forum, Pencil Pro support: https://discourse.shapr3d.com/t/apple-pencil-pro-support/33643
- Digital Production, Plasticity 2026.2, Oct 21 2026: https://digitalproduction.com/2026/10/21/plasticity-2026-2 ; 2026.1, Apr 21 2026: https://digitalproduction.com/2026/04/21/plasticity-2026-1/
- FreeCAD 1.1 release, Mar 25 2026: https://blog.freecad.org/2026/03/25/freecad-version-1-1-released/
- Digital Production, Rhino 9, Nov 18 2026 (ships per article, McNeel pages still say WIP `[unverified]`): https://digitalproduction.com/2026/11/18/rhino-9-patches-subds-and-the-ai-in-the-room/ ; https://www.rhino3d.com/9/new/
- nTop 5: https://www.ntop.com/resources/product-updates/ntop-5/ (no 2026 release found)
- Zoo Zookeeper (Jan 2026): https://zoo.dev/research/zookeeper
- Fabbaloo on text-to-CAD, Jun 2026: https://www.fabbaloo.com/?p=238331
