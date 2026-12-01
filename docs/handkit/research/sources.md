# HandKit research sources (2026-11-26)

Every link used in `design-rules.md` and `compare.md`, with the licence where one applies.

**Copy column:**

| Value | Meaning |
|---|---|
| **copy** | Geometry or files may be reused in HandKit, an open project that may be sold, with attribution and the licence's terms. |
| **copy (SA)** | As copy, but derivatives must carry the same licence. |
| **learn** | Non-commercial or unknown licence: read it, take ideas and numbers, redraw from scratch. |
| **ref** | A paper, datasheet or article: cite it, do not copy text. |

Licences were read from the repo LICENSE file or the official page on 2026-11-26. "Unverified"
means only a secondary source or a mirror states it.

## Open hands

| Id | Source | Licence | Copy |
|---|---|---|---|
| S1 | ORCA hand paper, arXiv 2504.04259: https://arxiv.org/html/2504.04259v2 (v1: https://arxiv.org/html/2504.04259v1) | paper | ref |
| S2 | ORCA v2 platform paper, arXiv 2606.14561: https://arxiv.org/html/2606.14561 | paper; states code MIT | ref |
| S3 | ORCA core software: https://github.com/orcahand/orca_core | MIT | copy (code) |
| S4 | ORCA description, URDF and MJCF `v2/scene_combined.xml`: https://github.com/orcahand/orcahand_description | MIT | copy (sim files) |
| S4b | ORCA CAD (Fusion files via orcahand.com) | no licence found; a wiki claims CC non-commercial (unverified): https://aiwiki.ai/wiki/orca_hand | learn |
| S5 | ORCA v1 on iFixit, BOM and motors: https://www.ifixit.com/Device/ORCA_v1 | page | ref |
| S6 | LEAP hand paper, arXiv 2309.06440: https://arxiv.org/html/2309.06440 | paper | ref |
| S7 | LEAP hand API: https://github.com/leap-hand/LEAP_Hand_API | code MIT; CAD CC BY-NC-SA | code copy, CAD learn |
| S8 | LEAP hand v2: https://v2.leaphand.com/ | no licence; CAD on request | learn |
| S9 | LEAP hand v2 Adv: https://v2-adv.leaphand.com/ and https://github.com/leap-hand/LEAP_Hand_V2_Adv_API | no licence stated | learn |
| S10 | MuJoCo Menagerie `leap_hand`: https://github.com/google-deepmind/mujoco_menagerie/tree/main/leap_hand | MIT | copy (sim) |
| S11 | DexHand V1.0 (TheRobotStudio): https://github.com/TheRobotStudio/V1.0-Dexhand (issues: https://github.com/TheRobotStudio/V1.0-Dexhand/issues) | CC BY-NC-SA 4.0 | learn |
| S12 | DexHand licence page: https://www.dexhand.org/license and https://www.dexhand.org/ | CC BY-NC-SA 4.0 | learn |
| S13 | DexHand URDF (ROS 2): https://github.com/iotdesignshop/dexhand_description | licence not named | learn |
| S14 | AmazingHand (Pollen Robotics): https://github.com/pollen-robotics/AmazingHand (issues: https://github.com/pollen-robotics/AmazingHand/issues) | software Apache-2.0; mechanical CC BY 4.0 | **copy** (attribution) |
| S15 | AmazingHand 3D printing tips PDF: https://raw.githubusercontent.com/pollen-robotics/AmazingHand/main/docs/AmazingHand_3DprintingTips.pdf | CC BY 4.0 | copy |
| S16 | AmazingHand blog: https://huggingface.co/blog/pollen-robotics/amazing-hand ; Seeed wiki: https://wiki.seeedstudio.com/hand_amazinghand/ | pages | ref |
| S17 | InMoov hand and i2Hand: https://inmoov.fr/inmoov-hand | CC BY-NC 3.0 | learn |
| S18 | InMoov hand and forearm tutorial: https://inmoov.fr/hand-and-forarm/ | CC BY-NC (site) | learn |
| S19 | InMoov tendon lining and tightening, with user comments: https://inmoov.fr/lining-and-tighting-the-tendons/ | CC BY-NC (site) | learn |
| S20 | InMoov forum on servo torque and friction: https://groups.google.com/g/inmoov/c/9E-mELHNH_s | forum | ref |
| S21 | Yale OpenHand project: https://www.eng.yale.edu/grablab/openhand/ | CC BY-NC 3.0 | learn |
| S22 | Yale OpenHand hardware repo licence: https://github.com/grablab/openhand-hardware/blob/master/LICENSE.md (repo: https://github.com/grablab/openhand-hardware) | CC BY-NC 3.0 | learn |
| S23 | Yale Model T fabrication guide 0.5.2: https://www.eng.yale.edu/grablab/openhand/model%20t/Fabrication%20-%20Model%20T%200.5.2.pdf | CC BY-NC 3.0 | learn |
| S24 | Brunel Hand 2.0 docs mirror: https://devonh.github.io/Open-Bionics.github.io/3Dprinting/brunel | CC BY-SA 4.0 on mirrors (unverified) | copy (SA) only once confirmed |
| S25 | Brunel Hand 2.0 assembly guide: https://www.fablablivresp.prefeitura.sp.gov.br/sites/default/files/projetos/arquivos/brunel_hand_2.0_-_assembly_guide.pdf | as S24 | learn |
| S26 | Brunel hand ROS driver: https://index.ros.org/p/brunel_hand_ros/ | Apache-2.0 | copy (code) |
| S27 | e-NABLE Raptor Reloaded: https://youmagine.com/designs/raptor-reloaded-by-e-nable/technical | CC BY-SA 3.0 (YouMagine), NC on mirrors and e-NABLE terms | learn |
| S28 | e-NABLE Phoenix hand: https://enablingthefuture.org/phoenix-hand | e-NABLE non-commercial terms | learn |
| S29 | Kwawu Arm 3.0: https://www.printables.com/model/653545-kwawu-arm-30-wrap-version | CC BY 4.0 | **copy** (attribution) |
| S30 | e-NABLE hardware sources (cords, screws): https://enablingthefuture.org/hardware-sources/ | page | ref |
| S31 | Raptor Reloaded build page: https://enablingthefuture.org/upper-limb-prosthetics/raptor-reloaded ; parts kit: https://hackster.io/products/buy/6129 | pages | ref |
| S32 | RUKA hand code: https://github.com/ruka-hand/RUKA | MIT (code, MuJoCo XML in `assets/`); CAD on Onshape, licence not stated | code/sim copy, CAD learn |
| S33 | RUKA paper, arXiv 2504.13165: https://arxiv.org/html/2504.13165v1 | paper | ref |
| S34 | RUKA print instructions: https://ruka.gitbook.io/instructions/hardware/3d-print-parts.md | docs | ref |
| S35 | RUKA-v2 paper, arXiv 2603.26660: https://arxiv.org/html/2603.26660v2 | paper | ref |
| S36 | BiDexHand repo, STEP and STL: https://github.com/wengmister/BiDexHand | MIT | **copy** |
| S37 | BiDexHand paper, arXiv 2504.14712: https://arxiv.org/html/2504.14712v2 | paper | ref |
| S38 | BiDexHand BOM: https://github.com/wengmister/BiDexHand/blob/main/BOM.md | MIT | copy |
| S39 | CRAFT hand, arXiv 2603.12120: https://arxiv.org/html/2603.12120v1 | open release announced, licence not named | learn |
| S40 | Open Parametric Hand (Cambridge), arXiv 2410.18633: https://arxiv.org/html/2410.18633v1 ; code https://github.com/kg398/100_fingers | paper CC BY-NC-SA 4.0; code licence not checked | learn |

## Reference hands and simulation models

| Id | Source | Licence | Copy |
|---|---|---|---|
| S41 | MuJoCo Menagerie README (licence table): https://github.com/google-deepmind/mujoco_menagerie | per folder | see below |
| S42 | Menagerie `shadow_hand` (`right_hand.xml`, `left_hand.xml`): https://github.com/google-deepmind/mujoco_menagerie/tree/main/shadow_hand | Apache-2.0 | copy (sim) |
| S43 | Menagerie `shadow_dexee` (`shadow_dexee.xml`, MuJoCo 3.1.7 or later): https://github.com/google-deepmind/mujoco_menagerie/tree/main/shadow_dexee | Apache-2.0 | copy (sim) |
| S44 | Menagerie `wonik_allegro` (`right_hand.xml`, V3): https://github.com/google-deepmind/mujoco_menagerie/tree/main/wonik_allegro | BSD-2-Clause | copy (sim) |
| S45 | Menagerie `tetheria_aero_hand_open` (`right_hand.xml`) and paper arXiv 2608.28578: https://github.com/google-deepmind/mujoco_menagerie/tree/main/tetheria_aero_hand_open , https://arxiv.org/html/2608.28578 | Apache-2.0 (model) | copy (sim) |
| S46 | Shadow Dexterous Hand E technical specification (2025-09): https://shadowrobot.com/wp-content/uploads/2025/09/shadow_dexterous_hand_e_technical_specification.pdf | datasheet | ref |
| S47 | Allegro hand V4 listing: https://www.knoxlabs.com/products/wonik-robotics-allegro-hand-v4 ; https://humanoid.guide/product/allegro-hand-v4/ | pages | ref |
| S48 | Inspire RH56DFX: https://humanoid.guide/product/rh56dfx/ ; https://www.knoxlabs.com/products/inspire-robots-rh56dfx-dexterous-hand | pages | ref |
| S49 | RH56DFX sim-to-real model (Correll lab): https://correlllab.github.io/rh56dfx.html ; paper https://arxiv.org/abs/2603.08988 | model licence not stated | learn |
| S49b | Inspire URDFs: dex-urdf `inspire_hand_right.urdf` (https://github.com/dexsuite/dex-urdf) and ARC-KIST `Inspire_hand_description` | dex-urdf CC BY-NC-SA 4.0; ARC-KIST not checked | learn |
| S50 | MuJoCo modelling guide (tendons, wrapping, sidesite, contacts, timestep, refsafe): https://mujoco.readthedocs.io/en/stable/modeling.html | Apache-2.0 docs | ref |
| S51 | MuJoCo computation (actuator force law, tendon moment arm): https://mujoco.readthedocs.io/en/stable/computation/index.html | docs | ref |
| S52 | MuJoCo XML reference (tendon attributes): https://mujoco.readthedocs.io/en/stable/XMLreference.html | docs | ref |
| S53 | MuJoCo Playground, arXiv 2502.08844 (LEAP armature and friction method): https://arxiv.org/html/2502.08844v1 | paper | ref |
| S54 | SO-101 MJCF with STS3215 parameters (TheRobotStudio): https://raw.githubusercontent.com/TheRobotStudio/SO-ARM100/main/Simulation/SO101/so101_new_calib.xml ; Menagerie copy `robotstudio_so101` | Apache-2.0 | copy (sim) |
| S55 | LeRobot SO follower servo settings: https://raw.githubusercontent.com/huggingface/lerobot/main/src/lerobot/robots/so_follower/so_follower.py | Apache-2.0 | ref |
| S56 | SO-101 gain derivation notes: https://github.com/Gregory119/RBE501-RL-arm-project/blob/main/gymnasium_env/README.md | repo | ref |
| S62 | obj2mjcf (CoACD decomposition; repo archived): https://github.com/kevinzakka/obj2mjcf | MIT | tool |
| S121 | DexHand vs LEAP comparison (secondary): https://joel-baptista.github.io/phd-weekly-report/posts/dex_vs_leap | blog | ref (it contains text addressed to automated readers, ignored) |

## Actuators

| Id | Source | Note |
|---|---|---|
| S57 | Feetech STS3215 (7.4 V, 1:345) datasheet: https://www.mantech.co.za/datasheets/products/sts3215-200620a-1.pdf | stall 16.5 kg cm at 6 V, 19.5 at 7.4 V; 70 C cutoff |
| S58 | DFRobot STS3215 listings: https://www.dfrobot.com/product-2961.html , https://www.dfrobot.com/product-2962.html | specs |
| S59 | Waveshare ST3215 (12 V) wiki: https://www.waveshare.com/wiki/ST3215_Servo | 30 kg cm, 2.7 A stall |
| S60 | STS register map (Rust crate source): https://docs.rs/crate/st3215/latest/source/src/registers.rs ; table: https://aifitlab-wiki.super.site/feetech-servo-motor-docs/feetech-sts-servo-memory-table-analysis | protection registers |
| S61 | SO-ARM100 issue 134, STS3215 thermal test (mirror): https://github-users.yhajoa.workers.dev/TheRobotStudio/SO-ARM100/issues/134 | 48 C static, 71 C at 110 min cycling |
| S128 | SO-101 part fixed to STS3215 horn with 4 x M3 x 6: https://makerworld.com/en/models/3452342 | horn pattern (unverified) |

## Anatomy and human performance

| Id | Source |
|---|---|
| S63 | Buchholz and Armstrong 1992, J Biomech 25(2):149-162: https://deepblue.lib.umich.edu/handle/2027.42/30224 |
| S64 | 2020 re-analysis of hand segment ratios on 71 patients: https://informahealthcare.com/doi/abs/10.1080/10255842.2020.1851367 |
| S65 | ANSUR II hand size percentiles: https://madegooddesigns.com/tools/hand-size-chart/ |
| S66 | Bullock, Borras and Dollar 2012, hand kinematics review: https://www.eng.yale.edu/grablab/pubs/Bullock_BIOROB2012.pdf |
| S67 | Hollister et al. 1992, thumb CMC axes: https://zendy.io/title/10.1002/jor.1100100319 |
| S68 | In-vivo thumb CMC axes: https://pmc.ncbi.nlm.nih.gov/articles/PMC4574857 |
| S69 | ROM norms (Queen's): https://elentra.healthsci.queensu.ca/community/carpaltunnelsyndrome:clinical_presentation/physical/motor |
| S70 | ROM table attributed to AAOS: https://cdn-links.lww.com/permalink/prsgo/b/prsgo_8_6_2020_04_17_hendriks_gox-d-20-00155r2_sdc1.pdf |
| S71 | Valero-Cuevas 1998, index fingertip forces: https://valerolab.org/Papers/Valero-CuevasJOB1998.pdf |
| S72 | Mathiowetz 1985 pinch norms (reproduced): https://cdn.clinicaltrials.gov/large-docs/88/NCT02736188/SAP_000.pdf |
| S73 | Finger joint peak velocities: https://pmc.ncbi.nlm.nih.gov/articles/PMC10296280 |
| S74 | Bowden-driven hand (XC330, spring-wrapped PTFE), arXiv 2512.24657: https://arxiv.org/html/2512.24657v1 |
| S75 | 5th CMC mobility: https://searchworks.jioinstitute.edu.in/articles/cmedm__8330771 |

## FDM, fasteners, materials

| Id | Source |
|---|---|
| S76 | Bambu hole accuracy post: https://makerworld.com/en/community/post/1249520 |
| S77 | Undersized holes thread: https://forum.v1engineering.com/t/holes-printing-undersized/11345 |
| S78 | Holes in 3D printing, vertical vs horizontal: https://pollen.am/design_for_3d_printing_holes |
| S79 | Nophead polyholes: https://hydraraptor.blogspot.com/2011/02/polyholes.html |
| S80 | Small hole calibration: https://softsolder.com/2011/11/25/thing-o-matic-small-hole-calibration/ |
| S81 | MIT fab class 3D printing design rules (clearances): https://fab.cba.mit.edu/classes/863.20/CBA/people/group/reports/3d.html |
| S82 | Tolerance fit test coupon: https://makerworld.com/en/models/2820462-tolerance-fit-test |
| S83 | Bambu PETG Basic TDS: https://www.additive-x.com/shop/mpattachments/file/viewonline/id/580/product_id/2330 |
| S84 | Prusament PETG V0 TDS: https://cdn.shopify.com/s/files/1/1745/6181/files/prusament-petg-v0-technical-data-sheet.pdf |
| S85 | Prusament PETG TDS: https://cdn.shopify.com/s/files/1/1745/6181/files/PETG_TechSheet_ENG.pdf |
| S86 | igus 3D print tribology test: https://www.igus.eu/info/3d-print-tribology-test |
| S87 | Wall thickness for load-bearing holes (forum, anecdotal): https://endless-sphere.com/sphere/threads/any-engineering-geeks-3d-printed-frame.102067/post-1492534 |
| S88 | CNC Kitchen M3 inserts: https://3djake.com/cnc-kitchen/threaded-inserts-m3-standard |
| S89 | CNC Kitchen M2 inserts: https://3djake.com/cnc-kitchen/threaded-inserts-m2-standard |
| S90 | CNC Kitchen insert tips: https://www.cnckitchen.com/blog/tipps-amp-tricks-fr-gewindeeinstze-im-3d-druck-3awey |
| S91 | ISO 4762 socket head dimensions: https://engineersedge.com/iso_socket_head_screw.htm |
| S92 | ISO 7380 button head dimensions: https://engineersedge.com/iso_socket_button_head.htm |
| S93 | ISO 2768 tolerance tables: https://www.wevolver.com/article/iso-2768-general-tolerances-tables-classes-current-status |
| S127 | PETG anisotropy (Weibull study, 30 MPa in Z): https://espace2.etsmtl.ca/32374/1/83%20-%20Weibull%20analysis%20of%20the%20effect%20of%20d.pdf |
| S130 | PETG creep claim (unsourced page, unverified): https://kanrog.github.io/printed_frame_material.html |
| S131 | Printed PETG creep, MDPI Polymers 2025: https://www.mdpi.com/2073-4360/17/15/2075 |

## Tendons, sheaths, friction

| Id | Source |
|---|---|
| S94 | Dyneema SK75 tech sheet: https://pelicanrope.com/content/PDFs/DyneemaSK75_Tech_Sheet.pdf |
| S95 | Samson, understanding creep: https://samsonrope.com/resources/general/understanding-creep |
| S96 | Creep in HMPE mooring lines: https://www.rivieramm.com/expert-views/mooring-lines-dont-be-afraid-of-creep |
| S97 | US Sailing Dyneema lifelines (knot 40 to 50 %, splice 90 to 100 %): https://www.ussailing.org/wp-content/uploads/2018/01/Dyneema-Spectra-Lifeline-Revision-Jan-2014.pdf |
| S98 | Knot tear test: https://www.yacht.de/en/equipment/cordage/tear-test-this-is-how-much-knots-in-ropes-reduce-the-breaking-load/ |
| S99 | RYA HMPE rope (knots, D/d): https://www.rya.org.uk/knowledge/safety/look-after-yourself/hmpe-rope |
| S100 | Braid fishing knot strengths: https://www.sportfishingmag.com/best-fishing-knots-main-line-to-terminal-gear/ |
| S101 | Rope fatigue and D/d: https://www.sail-world.com/news/197886/Fatigue-and-its-effect-on-rope-performance |
| S102 | Tendon termination comparison (Tokyo Tech): https://t2r2.star.titech.ac.jp/rrws/file/CTT100769033/ATD100000413/ |
| S103 | MM-Hand (ST3215, Dyneema, sheath length vs force), arXiv 2604.17245: https://arxiv.org/html/2604.17245 |
| S104 | PACT friction loss, arXiv 2611.05302: https://arxiv.org/pdf/2611.05302 |
| S105 | Anthropomorphic finger transmission efficiency: https://www.ncbi.nlm.nih.gov/pmc/articles/PMC11201696/ |
| S106 | Bowden cable mu 0.04, arXiv 2604.20893: https://arxiv.org/pdf/2604.20893 |
| S107 | Tendon-sheath friction 0.04 to 0.2, arXiv 2512.06192: https://arxiv.org/pdf/2512.06192 |
| S108 | NASA UHMWPE friction on steel: https://ntrs.nasa.gov/api/citations/19830017611/downloads/19830017611.pdf |
| S109 | Zeus PTFE tube bend radius: https://www.zeusinc.com/resources/summary-material-properties/bend-radius/ |
| S110 | UHMWPE tendon mu 0.04 to 0.08 (patent US 11357585): https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/11357585 |
| S126 | Dyneema SK78 temperature range: https://dyneema.com/sectors/offshore-energy/engineered-lifting-slings |
| S129 | e-NABLE Osprey (elastic return cuts grip): https://enablingthefuture.org/osprey-hand/ |

## Sensing and cosmetics

| Id | Source |
|---|---|
| S111 | Interlink FSR 400: https://www.interlinkelectronics.com/fsr-400 |
| S112 | ReSkin: https://ai.meta.com/blog/reskin-a-versatile-replaceable-low-cost-skin-for-ai-research-on-tactile-perception/ |
| S113 | AnySkin, arXiv 2409.08276: https://arxiv.org/html/2409.08276v2 |
| S114 | Nori A3 (current as force proxy), arXiv 2605.16537: https://arxiv.org/pdf/2605.16537 |
| S115 | 1X NEO: https://www.1x.tech/neo , https://1x.tech/discover/introducing-neo-gamma |
| S116 | Optimus Gen 2 teardown commentary: https://engnadeau.substack.com/p/exploring-teslas-gen-2-optimus-humanoid |
| S117 | N52 6 x 2 mm disc pull: https://www.jc-magnetics.com/6mmx2mm-magnet-disc-N52 |
| S118 | N52 9 x 3 mm disc, pull vs shear: https://www.supermagnete.de/eng/disc-magnets-neodymium/disc-magnet-9mm-3mm_S-09-03-N52N |
| S119 | Bayer snap-fit design guide: https://fab.cba.mit.edu/classes/S62.12/people/vernelle.noel/Plastic_Snap_fit_design.pdf |
| S120 | Fictiv snap-fit design: https://www.fictiv.com/articles/how-to-design-snap-fit-components |

## Permissive simulation models for the simulation workstream

Links only, nothing downloaded.

| Model | Path | Licence | Why |
|---|---|---|---|
| Aero Hand Open | `mujoco_menagerie/tetheria_aero_hand_open/right_hand.xml` | Apache-2.0 | Spatial tendons on wrap cylinders, Feetech servos, published sim-to-real numbers |
| Shadow Hand E3M5 | `mujoco_menagerie/shadow_hand/right_hand.xml` | Apache-2.0 | Human-size proportions, fixed-tendon DIP/PIP coupling |
| Shadow DEX-EE | `mujoco_menagerie/shadow_dexee/shadow_dexee.xml` | Apache-2.0 | Soft and hard contact classes |
| LEAP | `mujoco_menagerie/leap_hand/right_hand.xml` | MIT | Dynamixel-scale dynamics |
| Allegro V3 | `mujoco_menagerie/wonik_allegro/right_hand.xml` | BSD-2-Clause | Exclude pairs, primitive collisions |
| ORCA | `orcahand/orcahand_description` `v2/scene_combined.xml` (+ URDF) | MIT | Closest layout; joint-driven, no tendons; masses measured |
| RUKA | `ruka-hand/RUKA` `assets/` MuJoCo XML | MIT | Forearm tendon hand |
| SO-101 | `TheRobotStudio/SO-ARM100` `Simulation/SO101/so101_new_calib.xml`, Menagerie `robotstudio_so101` | Apache-2.0 | STS3215 joint and actuator parameters |

## Second pass: DFA, glue-free joining, DfAM, industrial design (used by `dfa-dfm-id.md`)

| Id | Source |
|---|---|
| S140 | Boothroyd DFA lecture (minimum part count flowchart, E_M = 3 N_min / T_M): https://www.scribd.com/doc/4354891/Lecture-5-DFA-Boothro |
| S141 | DFA engineering guide (criteria, index grading, per-operation times, 30 deg x 0.5 mm lead-ins; secondary): https://www.fabflow.app/blog/design-for-assembly-dfa-complete-engineering-guide |
| S142 | DFMA chapter 6 (ideal time 2.93 s): https://pressbooks.palni.org/designmanufactureassembly/chapter/chapter-6/ ; https://www.engineeringtoolbox.com/dfa-design-for-assembly-index-d_1646.html ; https://www.dfma.com/forum/2013pdf/Range.pdf |
| S143 | DFA redesign example 0.29 to 0.90 (Clemson DETC2011): https://cecas.clemson.edu/cedar/wp-content/uploads/2017/03/DETC2011-47530.pdf |
| S144 | Modified Westinghouse DFA score sheet (handling, insertion, fastening times): http://qbdworks.com/wp-content/uploads/2013/06/dfa.scoresheet.pdf |
| S145 | Designing for FDM production parts (text sizes, teardrop holes): https://cad.grabcad.com/tutorials/designing-for-fdm-production-parts |
| S146 | DLR Hand II: https://www.dlr.de/en/rm/research/robotic-systems/hands/hand-ii ; DLR Smarthand: https://elib.dlr.de/223506/1/Smarthand-3.pdf |
| S147 | Aero Hand Open README (finger modules for quick replacement): https://raw.githubusercontent.com/TetherIA/aero-hand-open/main/README.md |
| S148 | Alt-Bionics Surge finger replacement (5 screws): https://humanoidroboticstechnology.com/videos/alt-bionics-surge-hand-finger-replacement-guide/ |
| S149 | CNC Kitchen, inserts vs nuts vs screws in PETG: https://www.cnckitchen.com/blog/helicoils-threaded-insets-and-embedded-nuts-in-3d-prints-strength-amp-strength-assessment |
| S150 | Hubs, threaded fasteners in 3D prints: https://www.hubs.com/blog/knowledge-base/how-assemble-3d-printed-parts-threaded-fasteners ; self-tapping hole test: https://makerworld.com/en/community/post/1182854 |
| S151 | Shadow maintenance docs: https://dexterous-hand.readthedocs.io/en/latest/user_guide/mh_mechanical_maintenance.html ; IEEE Spectrum: https://spectrum.ieee.org/robot-hand-shadow-robot-company ; DEX-EE spec: https://shadowrobot.com/wp-content/uploads/2026/05/Shadow-DEX-EE-Series-Technical-Specifications.pdf |
| S152 | Formlabs printed jigs case study (vendor): https://formlabs.com/blog/reducing-costs-and-lead-time-in-manufacturing-with-3D-printed-jigs-fixtures-and-toolings/ |
| S153 | Stratasys jigs and fixtures guide (vendor): https://www.stratasys.com/en/resources/resource-guides/3d-printed-jigs-and-fixtures/ |
| S154 | Endo et al., Trans. JSME 84(864), Dyneema terminations (same document as S102): https://t2r2.star.titech.ac.jp/rrws/file/CTT100769033/ATD100000413/ |
| S155 | Crimping practice on braid: https://saltwatersportsman.com/crimping-on-mono-and-cable ; https://www.sportfishingmag.com/story/gear/how-to-make-good-crimps/ |
| S156 | Harken Micro Cam-Matic, 2 to 6 mm line: https://sailrite.com/Harken-Micro-Cam-Cleat |
| S157 | BASF snap-fit design (Q factor, L/t above 10): https://ulprospector.ul.com/1248/snapfit-3/ |
| S158 | Formlabs snap-fit enclosures (arms in XY): https://formlabs.com/blog/designing-3d-printed-snap-fit-enclosures |
| S159 | PETG bearing seat study (25.8 mm for 26 mm): https://scidar.kg.ac.rs/bitstream/123456789/22638/1/M24-JovanovicPesic-Tribology%20in%20industry.pdf |
| S160 | University of York 3DP tolerances and fits: https://uoy.atlassian.net/wiki/spaces/TSS/pages/286918165/3DP+Tolerances+and+Fits |
| S161 | CNC Kitchen insert datasheet check (1,400 N, hole sensitivity): https://www.cnckitchen.com/blog/are-our-heat-set-insert-datasheets-wrong |
| S162 | Hubs living hinges: https://www.hubs.com/knowledge-base/how-design-living-hinges-3d-printing/ |
| S163 | K&J Magnetics D42 (6.35 x 3.2 mm): https://www.kjmagnetics.com/d42-n52-neodymium-disc-magnet |
| S164 | Embedding magnets, temperature grades: https://pantheondesign.atlassian.net/wiki/spaces/docs/pages/10813526/Embedding+Magnets+in+a+Part |
| S165 | Print-pause magnet embedding: https://makerworld.com/en/community/post/968465 |
| S166 | Bambu PETG HF TDS (34 / 23 MPa, HDT, no annealing, drying): https://device.report/m/786f742fa054b8cdfea6c523800949d26b5fa3639447ef2cc6199ea0b27ad72e.pdf ; https://eu.store.bambulab.com/en-ro/products/petg-hf |
| S167 | Angled printing strength (secondary on CNC Kitchen): https://www.geeky-gadgets.com/angled-3d-printing-strength/ |
| S168 | Prusa, modelling with 3D printing in mind: https://help.prusa3d.com/article/modeling-with-3d-printing-in-mind_164135 |
| S169 | Fusion generative design additive constraint (45 deg default): https://help.autodesk.com/cloudhelp/ENU/Fusion-GenerativeDesign/files/GD-ADDITIVE-REF.htm |
| S170 | Hubs, designing parts for FDM: https://www.hubs.com/knowledge-base/how-design-parts-fdm-3d-printing/ ; key considerations: https://www.hubs.com/knowledge-base/key-design-considerations-3d-printing/ |
| S171 | Bridge test (community): https://makerworld.com/models/1916063 ; EduHK deck: https://www.eduhk.hk/3d-arch/talk.pdf |
| S172 | PETG bridging on a P1S (forum, anecdotal): https://forum.bambulab.com/t/p1s-with-ams-will-not-bridge-petg-acceptably/78287 |
| S173 | Teardrop hole angles: https://hackaday.io/project/180210/log/195182 |
| S174 | 3D printing holes guide: https://all3dp.com/2/3d-printing-holes-screw-guide/ |
| S175 | Bambu Studio elephant foot: https://wiki.bambulab.com/en/software/bambu-studio/parameter/elephant-foot ; release note 1.8.4: https://wiki.bambulab.com/en/software/bambu-studio/release/release-note-1-8-4 |
| S176 | Protolabs FDM (0.8 mm wall): https://www.protolabs.com/en-gb/services/3d-printing/fused-deposition-modelling/ ; Stratasys FDM guide: https://www.stratasys.com/siteassets/sdm/content---website-storage/design-guides/dg_sdm_fdm_0725a.pdf |
| S177 | UZH FDM design guideline (3 mm minimum pin): https://www.amf.uzh.ch/dam/jcr:fd1ee024-1a98-488b-89ec-ffd85befa786/Design-Guideline-FDM.pdf |
| S178 | Print-in-place hinge clearance: https://jlc3dp.com/blog/print-in-place-hinge ; https://www.snapmaker.com/blog/3d-printed-hinges/ |
| S179 | CNC Kitchen extrusion width and perimeters: https://cnckitchen.com/blog/the-effect-of-extrusion-width-on-strength-and-quality-of-3d-prints |
| S180 | Stronger FDM prints (perimeters vs infill, secondary): https://3dprinting.com/how-to/how-to-get-stronger-fdm-3d-prints/ |
| S181 | Strongest infill pattern (secondary): https://all3dp.com/2/strongest-infill-pattern/ |
| S182 | PETG shrinkage (secondary): https://3dprinterly.com/pla-abs-petg-shrinkage-compensation-in-3d-printing/ ; https://www.3dsourced.com/guides/3d-print-shrink-pla-abs-petg/ |
| S183 | Bambu filament table and plates: https://wiki.bambulab.com/en/general/filament-guide-material-table ; https://wiki.bambulab.com/en/filament-acc/acc/plates |
| S184 | Fusion automatic orientation (support volume ranking): https://help.autodesk.com/cloudhelp/ENU/Fusion-CAM/files/MFG-AM-AUTOMATIC-ORIENTATION.htm |
| S185 | Autodesk Alias continuity and Class-A: https://help.autodesk.com/cloudhelp/2014/ENU/Alias/files/GUID-9DD73E22-A5EF-4952-BB84-2CEE2109993C.htm ; https://help.autodesk.com/cloudhelp/2024/ENU/Alias-Getting-Started/files/theory-builders/GUID-64611955-D2CC-44F2-98F0-D4F1FE931D8B.html ; Onshape zebra: https://cad.onshape.com/help/Content/View/zebra_stripes.htm |
| S186 | Squircle curvature: https://www.johndcook.com/blog/2018/02/13/squircle-curvature/ ; iPhone geometry commentary: https://www.yankodesign.com/2018/02/22/the-perfect-iphones-imperfect-geometry/ |
| S187 | Fillet design guide (inner and outer radii): https://rjcmold.com/guides/fillet-design-guide/ |
| S188 | Fusion fillet best practices: https://www.autodesk.com/products/fusion-360/blog/get-smart-with-fusion-360-fillet-best-practices/ |
| S189 | Parting lines and molded tolerances: https://fabcon.com/articles/?p=309 |
| S190 | Shadow line (underbite) for enclosures: https://hackaday.com/2023/08/07/enhance-your-enclosures-with-a-shadow-line |
| S191 | Automotive gap and flush specs: https://www.manualslib.com/manual/1973750/Dodge-Zb-2005.html?page=1006 ; https://www.lrman.ru/en/freelander/1/carcass/geometry/size_of_gaps_and_profiles |
| S192 | Gap parallelism patent: https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/4666303 |
| S193 | Figure 03 introduction: https://www.figure.ai/news/introducing-figure-03 |
| S194 | Figure 03 coverage: https://www.therobotreport.com/figure-ai-designs-figure-03-humanoid-ai-home-use-scaling/ ; https://www.urdesignmag.com/figure-03-ai-humanoid-robot-design/ |
| S195 | Apple MacBook corner radii commentary: https://www.yankodesign.com/2026/03/13/apple-finally-rounded-the-macbooks-corners-after-18-years/amp/ |
| S196 | Dyson design language: https://dyson.co.uk/discover/news/latest/dyson-Clerkenwell-Design-Week ; https://techradar.com/home/vacuums/were-not-hiding-how-things-work-were-expressing-it-i-sat-down-with-jake-dyson-to-talk-radical-product-design-and-why-your-favorite-vacuum-and-hair-dryer-look-like-nothing-else-on-the-planet |
| S197 | Optimus hand (22 DOF, forearm actuators): https://electrek.co/2024/11/29/tesla-unveils-upgraded-optimus-robot-hand-but-impressive-demo-is-again-teleoperated/ ; https://driveteslacanada.ca/news/new-tesla-patents-reveal-optimus-v3-hand-human-muscles-tendons/ |
| S198 | Bambu PLA Matte TDS: https://www.additive-x.com/shop/mpattachments/file/viewonline/id/513/product_id/2261 |
| S199 | Bambu adaptive layer height: https://wiki.bambulab.com/en/software/bambu-studio/adaptive-layer-height |
| S200 | Bambu Studio seams and scarf seam: https://wiki.bambulab.com/en/software/bambu-studio/Seam ; OrcaSlicer seam settings: https://www.orcaslicer.com/wiki/print%5Fsettings/quality/quality_settings_seam.html |
| S201 | Bambu Studio ironing: https://wiki.bambulab.com/en/software/bambu-studio/parameter/ironing |
| S202 | Fuzzy skin (PrusaSlicer defaults): https://help.prusa3d.com/en/article/fuzzy-skin_246186/ ; https://all3dp.com/2/prusaslicer-fuzzy-skin-how-to-use-it/ |
| S203 | Bambu TPU 95A TDS: https://cdn.shopify.com/s/files/1/0645/5876/0155/files/Bambu_TPU_95A_Technical_Data_Sheet.pdf |
| S204 | Meyer et al., discrete differential-geometry operators: https://authors.library.caltech.edu/99186/2/diffGeoOps.pdf |
| S205 | MIT discrete curvature notes: https://groups.csail.mit.edu/gdpgroup/assets/68410_spring_2023/chapter5.pdf |
