import Foundation
import simd

/// Writers for a ``ParametricModel``: Fusion 360 script, OpenSCAD, JSON and a clean mesh.
///
/// Every dimension becomes a named parameter (Fusion user parameters, OpenSCAD variables), so
/// the model can be edited by changing numbers instead of pushing vertices.
public enum ParametricExporters {
    /// Thickness given to flat faces so they become solids (1 % of the model, 2 mm to 4 cm).
    static func plateThickness(_ model: ParametricModel) -> Float {
        let pts = model.primitives.map(\.origin)
        guard pts.count > 1 else { return 0.003 }
        let b = BoundingBox(points: pts)
        return max(0.002, min(0.04, simd_length(b.max - b.min) * 0.01))
    }

    static func mm(_ v: Float) -> String { String(format: "%.2f", v * 1000) }
    static func num(_ v: Float) -> String { String(format: "%.6f", v) }

    static func paramName(_ p: ParametricModel.Primitive, _ what: String) -> String {
        switch p.kind {
        case .plane: "face\(p.id)_\(what)"
        case .cylinder: "cyl\(p.id)_\(what)"
        case .sphere: "sph\(p.id)_\(what)"
        }
    }

    // MARK: OpenSCAD

    public static func openSCAD(_ model: ParametricModel) -> Data {
        let t = plateThickness(model)
        var s = "// SomaScan parametric model, millimetres. Edit the variables to change the shapes.\n"
        s += "// \(model.primitives.count) primitives explain \(Int(model.coverage * 100)) % of the scanned surface.\n\n"
        s += "plate = \(mm(t)); // thickness given to flat faces\n"
        for p in model.primitives {
            switch p.kind {
            case .plane:
                if let r = p.rectangle {
                    s += "\(paramName(p, "w")) = \(mm(r.x));\n\(paramName(p, "h")) = \(mm(r.y));\n"
                }
            case .cylinder:
                s += "\(paramName(p, "d")) = \(mm(p.radius * 2));\n\(paramName(p, "h")) = \(mm(p.height));\n"
            case .sphere:
                s += "\(paramName(p, "d")) = \(mm(p.radius * 2));\n"
            }
        }
        s += "\n$fn = 96;\n\n"
        for p in model.primitives {
            let f = p.frame
            let rows = (0..<3).map { r in "[\(num(f[0][r])), \(num(f[1][r])), \(num(f[2][r])), \(mm(f[3][r]))]" }
            s += "// \(p.name)\nmultmatrix([\(rows.joined(separator: ", ")), [0, 0, 0, 1]])\n"
            switch p.kind {
            case .plane:
                if p.rectangle != nil {
                    s += "    translate([0, 0, -plate]) linear_extrude(plate) square([\(paramName(p, "w")), \(paramName(p, "h"))], center = true);\n"
                } else {
                    let pts = p.outline.map { "[\(mm($0.x)), \(mm($0.y))]" }.joined(separator: ", ")
                    s += "    translate([0, 0, -plate]) linear_extrude(plate) polygon([\(pts)]);\n"
                }
            case .cylinder:
                s += "    cylinder(d = \(paramName(p, "d")), h = \(paramName(p, "h")));\n"
            case .sphere:
                s += "    sphere(d = \(paramName(p, "d")));\n"
            }
        }
        return Data(s.utf8)
    }

    // MARK: Fusion 360

    /// Python script for Fusion 360 (Utilities > Scripts and Add-Ins). Builds each primitive as
    /// a parametric body: dimensions driven by user parameters, placed with a move feature.
    public static func fusionScript(_ model: ParametricModel) -> Data {
        let t = plateThickness(model)
        var s = """
        # SomaScan parametric model for Autodesk Fusion. Run from Utilities > Scripts and Add-Ins.
        # Every dimension is a user parameter (Modify > Change Parameters).
        import adsk.core, adsk.fusion, traceback

        def run(context):
            ui = None
            try:
                app = adsk.core.Application.get()
                ui = app.userInterface
                doc = app.documents.add(adsk.core.DocumentTypes.FusionDesignDocumentType)
                design = adsk.fusion.Design.cast(app.activeProduct)
                design.designType = adsk.fusion.DesignTypes.ParametricDesignType
                root = design.rootComponent
                params = design.userParameters
                V = adsk.core.ValueInput.createByString
                def param(name, mm):
                    params.add(name, V('%.3f mm' % mm), 'mm', 'SomaScan')
                def place(body, o, x, y, z):
                    # o in mm; Fusion works in cm internally.
                    m = adsk.core.Matrix3D.create()
                    m.setWithCoordinateSystem(adsk.core.Point3D.create(o[0] / 10, o[1] / 10, o[2] / 10),
                                              adsk.core.Vector3D.create(*x), adsk.core.Vector3D.create(*y),
                                              adsk.core.Vector3D.create(*z))
                    coll = adsk.core.ObjectCollection.create()
                    coll.add(body)
                    mi = root.features.moveFeatures.createInput2(coll)
                    mi.defineAsFreeMove(m)
                    root.features.moveFeatures.add(mi)
                def new_body(profile, distance):
                    ext = root.features.extrudeFeatures.addSimple(profile, V(distance),
                        adsk.fusion.FeatureOperations.NewBodyFeatureOperation)
                    return ext.bodies.item(0)
                xy = root.xYConstructionPlane
                P = adsk.core.Point3D.create
                param('plate', \(mm(t)))

        """
        for p in model.primitives {
            let o = "(\(mm(p.origin.x)), \(mm(p.origin.y)), \(mm(p.origin.z)))"
            let x = "(\(num(p.uAxis.x)), \(num(p.uAxis.y)), \(num(p.uAxis.z)))"
            let y = "(\(num(p.vAxis.x)), \(num(p.vAxis.y)), \(num(p.vAxis.z)))"
            let z = "(\(num(p.axis.x)), \(num(p.axis.y)), \(num(p.axis.z)))"
            s += "        # \(p.name)\n"
            s += "        sk = root.sketches.add(xy)\n        sk.name = '\(p.name)'\n"
            switch p.kind {
            case .plane:
                if let r = p.rectangle {
                    let w = paramName(p, "w"), h = paramName(p, "h")
                    s += """
                            param('\(w)', \(mm(r.x)))
                            param('\(h)', \(mm(r.y)))
                            lines = sk.sketchCurves.sketchLines.addCenterPointRectangle(P(0, 0, 0), P(\(mm(r.x / 2)) / 10, \(mm(r.y / 2)) / 10, 0))
                            d = sk.sketchDimensions
                            d.addDistanceDimension(lines.item(0).startSketchPoint, lines.item(0).endSketchPoint,
                                adsk.fusion.DimensionOrientations.HorizontalDimensionOrientation, P(0, -1, 0)).parameter.expression = '\(w)'
                            d.addDistanceDimension(lines.item(1).startSketchPoint, lines.item(1).endSketchPoint,
                                adsk.fusion.DimensionOrientations.VerticalDimensionOrientation, P(1, 0, 0)).parameter.expression = '\(h)'

                    """
                } else {
                    let pts = p.outline.map { "P(\(mm($0.x)) / 10, \(mm($0.y)) / 10, 0)" }
                    s += "        pts = [\(pts.joined(separator: ", "))]\n"
                    s += "        for i in range(len(pts)):\n            sk.sketchCurves.sketchLines.addByTwoPoints(pts[i], pts[(i + 1) % len(pts)])\n"
                }
                s += "        body = new_body(sk.profiles.item(0), '-plate')\n"
            case .cylinder:
                let d = paramName(p, "d"), h = paramName(p, "h")
                s += """
                        param('\(d)', \(mm(p.radius * 2)))
                        param('\(h)', \(mm(p.height)))
                        c = sk.sketchCurves.sketchCircles.addByCenterRadius(P(0, 0, 0), \(mm(p.radius)) / 10)
                        sk.sketchDimensions.addDiameterDimension(c, P(\(mm(p.radius)) / 10, \(mm(p.radius)) / 10, 0)).parameter.expression = '\(d)'
                        body = new_body(sk.profiles.item(0), '\(h)')

                """
            case .sphere:
                let d = paramName(p, "d")
                s += """
                        param('\(d)', \(mm(p.radius * 2)))
                        r = \(mm(p.radius)) / 10
                        arc = sk.sketchCurves.sketchArcs.addByThreePoints(P(0, -r, 0), P(r, 0, 0), P(0, r, 0))
                        axis = sk.sketchCurves.sketchLines.addByTwoPoints(arc.startSketchPoint, arc.endSketchPoint)
                        sk.sketchDimensions.addRadialDimension(arc, P(r, r, 0)).parameter.expression = '\(d) / 2'
                        ri = root.features.revolveFeatures.createInput(sk.profiles.item(0), axis,
                            adsk.fusion.FeatureOperations.NewBodyFeatureOperation)
                        ri.setAngleExtent(False, V('360 deg'))
                        body = root.features.revolveFeatures.add(ri).bodies.item(0)

                """
            }
            s += "        body.name = '\(p.name)'\n        place(body, \(o), \(x), \(y), \(z))\n\n"
        }
        s += """
                app.activeViewport.fit()
            except:
                if ui:
                    ui.messageBox('SomaScan import failed:\\n{}'.format(traceback.format_exc()))

        """
        return Data(s.utf8)
    }

    // MARK: JSON

    public static func json(_ model: ParametricModel) throws -> Data {
        let enc = JSONEncoder()
        enc.outputFormatting = [.prettyPrinted, .sortedKeys]
        enc.dateEncodingStrategy = .iso8601
        return try enc.encode(model)
    }

    // MARK: Clean mesh

    /// Tessellates the primitives: an idealised, CAD clean mesh for STL, GLB or the viewer.
    public static func mesh(_ model: ParametricModel, segments: Int = 64) -> ScanMesh {
        var out = ScanMesh()
        let t = plateThickness(model)
        func add(_ part: ScanMesh) {
            let base = UInt32(out.positions.count)
            out.positions += part.positions
            out.indices += part.indices.map { $0 + base }
        }
        for p in model.primitives {
            var local = ScanMesh()
            switch p.kind {
            case .plane:
                let poly: [SIMD2<Float>]
                if let r = p.rectangle {
                    poly = [SIMD2(-r.x / 2, -r.y / 2), SIMD2(r.x / 2, -r.y / 2), SIMD2(r.x / 2, r.y / 2), SIMD2(-r.x / 2, r.y / 2)]
                } else {
                    poly = p.outline
                }
                local = prism(poly, height: t, offset: -t)
            case .cylinder:
                let circle = (0..<segments).map { i -> SIMD2<Float> in
                    let a = Float(i) / Float(segments) * 2 * .pi
                    return SIMD2(cos(a), sin(a)) * p.radius
                }
                local = prism(circle, height: p.height, offset: 0)
            case .sphere:
                local = sphere(radius: p.radius, segments: segments)
            }
            add(local.transformed(p.frame))
        }
        out.computeNormals()
        return out
    }

    /// Convex polygon extruded along local z from `offset` to `offset + height`, closed.
    static func prism(_ poly: [SIMD2<Float>], height: Float, offset: Float) -> ScanMesh {
        var m = ScanMesh()
        let n = poly.count
        guard n >= 3 else { return m }
        for p in poly { m.positions.append(SIMD3(p.x, p.y, offset)) }
        for p in poly { m.positions.append(SIMD3(p.x, p.y, offset + height)) }
        let un = UInt32(n)
        for i in 1..<(n - 1) {
            let a = UInt32(i), b = UInt32(i + 1)
            m.indices += [0, b, a]               // bottom, facing -z
            m.indices += [un, un + a, un + b]    // top, facing +z
        }
        for i in 0..<n {
            let a = UInt32(i), b = UInt32((i + 1) % n)
            m.indices += [a, b, un + b, a, un + b, un + a]
        }
        m.computeNormals()
        return m
    }

    static func sphere(radius r: Float, segments: Int) -> ScanMesh {
        var m = ScanMesh()
        let rings = max(8, segments / 2)
        for i in 0...rings {
            let th = Float(i) / Float(rings) * .pi
            for j in 0..<segments {
                let ph = Float(j) / Float(segments) * 2 * .pi
                m.positions.append(SIMD3(sin(th) * cos(ph), sin(th) * sin(ph), cos(th)) * r)
            }
        }
        for i in 0..<rings {
            for j in 0..<segments {
                let a = UInt32(i * segments + j), b = UInt32(i * segments + (j + 1) % segments)
                let c = a + UInt32(segments), d = b + UInt32(segments)
                m.indices += [a, c, b, b, c, d]
            }
        }
        m.computeNormals()
        return m
    }
}
