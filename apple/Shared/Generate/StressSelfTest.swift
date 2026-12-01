import Foundation
import SceneKit
import simd

/// The Stress test for `--selftest`: the sample bracket, a run with a face fixture and a face
/// force set up through the model as a tap would, the automatic setup, cancel, face picking and
/// the coloured preview geometry. Coarse voxels keep it to seconds.
@MainActor
enum StressSelfTest {
    static func checks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []

        // The sample part.
        guard let bracket = StressEngine.sample("bracket") else { return [(false, "stress sample bracket loads")] }
        let (lo, hi) = StressEngine.bounds(bracket)
        let size = hi - lo
        out.append((bracket.triangleCount > 0 && abs(size.x - 40) < 0.5 && abs(size.y - 16) < 0.5 && abs(size.z - 6) < 0.5,
                    "stress sample bracket loads (\(bracket.triangleCount) triangles, \(Int(size.x)) x \(Int(size.y)) x \(Int(size.z)) mm)"))
        out.append((StressEngine.materials().contains { $0.name == "PETG" }, "stress materials list PETG (\(StressEngine.materials().map(\.name).joined(separator: ", ")))"))

        // Face picking: the far end face, all of it facing +x.
        let end = StressEngine.pickFace(bracket, at: Vec3(40, 8, 3))
        let frame = StressEngine.faceFrame(bracket, triangles: end)
        out.append((!end.isEmpty && simd_dot(frame.normal, Vec3(1, 0, 0)) > 0.99 && abs(frame.center.x - 40) < 1e-3,
                    "stress pick_face returns the end face (\(end.count) triangles, normal \(String(format: "%.2f %.2f %.2f", frame.normal.x, frame.normal.y, frame.normal.z)))"))

        // The model set up by taps: a fixture on the end face, a force on the top.
        let m = StressModel()
        m.voxelOverride = 1
        m.addFixture()
        m.tap(at: Vec3(40, 8, 3), triangle: nil)
        m.addLoad(.force)
        m.tap(at: Vec3(14, 8, 6), triangle: nil)
        let load = m.cases.first?.loads.first
        out.append((m.readiness == nil && m.fixtures.first?.face != nil && load?.face != nil && simd_length((load?.force ?? .zero) - Vec3(0, 0, -50)) < 1e-6,
                    "stress fixture and force placed by taps on faces (force \(load.map { "\($0.force)" } ?? "none"))"))
        let introBefore = m.showsIntro
        do {
            let request = try m.requestJSON()
            let t = Date()
            let job = try StressJob(mesh: m.mesh, request: request)
            var stages = Set<String>()
            while job.progress.running {
                stages.insert(job.progress.stage)
                Thread.sleep(forTimeInterval: 0.01)
            }
            let r = try job.report()
            let field = job.field(case: nil, field: StressModel.Field.safety.rawValue)
            let vm = job.field(case: 0, field: StressModel.Field.vonMises.rawValue)
            let sf = r.minSafetyFactor
            out.append((sf.isFinite && sf > 0 && r.cases.count == 1 && (r.cases.first?.maxVonMises ?? 0) > 0,
                        "stress run on picked faces finishes: SF \(formatFactor(sf)), \(stressNumber(r.cases.first?.maxVonMises ?? .nan)) MPa, \(r.elements) voxels in \(String(format: "%.1f", Date().timeIntervalSince(t))) s (stages \(stages.sorted().joined(separator: ",")))"))
            let n = field?.vertexCount ?? 0
            out.append((n > 0 && field?.stress.count == n && vm?.stress.count == vm?.vertexCount && (vm?.stress.contains { $0 > 0 } ?? false),
                        "stress field has one value per vertex (\(field?.stress.count ?? 0) values, \(n) vertices)"))
            // The view model colours the part and marks where it is critical.
            m.apply(r, field: field, case: nil, as: .safety, job: job, request: request)
            let p = m.preview
            let g = p?.geometry()
            out.append((p?.coloredByStress == true && p?.vertexCount == n && (p?.triangleCount ?? 0) > 0 && g?.sources.count == 3
                        && m.shownResult?.criticalAt.x.isFinite == true && !m.stale && m.pane == .report,
                        "stress preview geometry coloured by safety factor (\(p?.vertexCount ?? 0) vertices, \(p?.triangleCount ?? 0) triangles)"))
            // One Setup / Report switch: the panel's pane drives what the part shows, and the
            // stage keeps only the metric menu, shown with the result.
            let reportShows = m.showResult && StressStage.showsMetricMenu(m)
            m.pane = .setup
            let setupShows = !m.showResult && !StressStage.showsMetricMenu(m)
            m.pane = .report
            out.append((reportShows && setupShows && m.showResult,
                        "stress Setup / Report has one owner: the panel pane drives the part, the stage keeps only the metric menu"))
            // The tip shows before the first run only, never over a finished result.
            out.append((introBefore && !m.showsIntro, "stress tip shows before the first run and hides over a result"))
            let scene = StressScene(theme: ViewportTheme(backgroundTop: .one, backgroundBottom: .one, highlight: .one, hover: .one, edge: .one))
            scene.update(m)
            out.append((scene.base.root.childNodes.contains { $0.name == StressScene.partName && $0.geometry != nil },
                        "stress scene shows the coloured part"))
            m.safetyTarget = 3
            out.append((m.stale, "stress report goes stale when the setup changes"))
        } catch {
            out.append((false, "stress run: \(error.localizedDescription)"))
        }

        // The automatic setup infers fixtures and loads.
        do {
            let a = StressModel()
            a.voxelOverride = 0.5
            a.automatic = true
            let job = try StressJob(mesh: a.mesh, request: try a.requestJSON())
            let r = try job.report()
            out.append((!r.inferred.isEmpty && !r.cases.isEmpty && r.minSafetyFactor > 0,
                        "stress automatic setup infers \(r.inferred.count) items over \(r.cases.count) cases (\(r.inferred.map(\.kind).joined(separator: ", ")))"))
        } catch {
            out.append((false, "stress automatic setup: \(error.localizedDescription)"))
        }

        // Cancel: a fine run stops after its current solve.
        do {
            let c = StressModel()
            c.voxelOverride = 0.5
            c.loadSampleSetup()
            for i in 2...6 {
                var l = StressModel.Load(name: "Load \(i)")
                l.face = c.cases[0].loads[0].face
                l.value = Double(10 * i)
                c.cases.append(StressModel.LoadCase(name: "Case \(i)", loads: [l]))
            }
            let job = try StressJob(mesh: c.mesh, request: try c.requestJSON())
            while job.progress.running && job.progress.stage != "solving" { Thread.sleep(forTimeInterval: 0.005) }
            job.cancel()
            let t = Date()
            var message = ""
            do { _ = try job.report() } catch { message = error.localizedDescription }
            let s = Date().timeIntervalSince(t)
            out.append((message.contains("cancel") && s < 20 && !job.progress.running, "stress job cancels (\(message), \(String(format: "%.1f", s)) s)"))
        } catch {
            out.append((false, "stress cancel: \(error.localizedDescription)"))
        }

        // The mode switch and Stress Here.
        let gm = GenerateModel(reading: "drone")
        gm.openStressTest(design: DesignModel())
        out.append((gm.mode == .stress && gm.stress.mesh != nil, "Stress Here opens Generate in Stress test mode"))
        return out
    }
}
