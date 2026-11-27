import SwiftUI

/// The Pro Lab's domains and tools. Each tool is a screen over one or more `ProEngine`
/// commands; the console reaches every command directly.
enum ProDomain: String, CaseIterable, Identifiable {
    case real, generative, mechanical, electronics, project
    var id: String { rawValue }

    var title: LocalizedStringKey {
        switch self {
        case .real: "Real to virtual"
        case .generative: "Generative"
        case .mechanical: "Mechanical"
        case .electronics: "Electronics"
        case .project: "Project"
        }
    }

    var tools: [ProTool] { ProTool.allCases.filter { $0.domain == self } }
}

enum ProTool: String, CaseIterable, Identifiable, Hashable {
    // Real to virtual
    case measure, testlab, scan, inspect, sensors
    // Generative
    case smoothing, surrogate, learning
    // Mechanical
    case tolerances, cam, fatigue
    // Electronics
    case stackup, sipi, spice, routing, system
    // Project
    case versions, console

    var id: String { rawValue }

    var domain: ProDomain {
        switch self {
        case .measure, .testlab, .scan, .inspect, .sensors: .real
        case .smoothing, .surrogate, .learning: .generative
        case .tolerances, .cam, .fatigue: .mechanical
        case .stackup, .sipi, .spice, .routing, .system: .electronics
        case .versions, .console: .project
        }
    }

    var title: LocalizedStringKey {
        switch self {
        case .measure: "Measure"
        case .testlab: "Physical test"
        case .scan: "Scan to CAD"
        case .inspect: "Inspection"
        case .sensors: "Sensor kit"
        case .smoothing: "Smoothing"
        case .surrogate: "Surrogate"
        case .learning: "Learning"
        case .tolerances: "GD&T and tolerances"
        case .cam: "CAM"
        case .fatigue: "Fatigue and motion"
        case .stackup: "Stackup and impedance"
        case .sipi: "Signal and power integrity"
        case .spice: "SPICE"
        case .routing: "Routing"
        case .system: "Multi-board"
        case .versions: "Versions"
        case .console: "Console"
        }
    }

    var symbol: String {
        switch self {
        case .measure: "ruler"
        case .testlab: "waveform.path.ecg"
        case .scan: "cube.transparent"
        case .inspect: "checkmark.seal"
        case .sensors: "sensor"
        case .smoothing: "scribble.variable"
        case .surrogate: "bolt.horizontal"
        case .learning: "brain"
        case .tolerances: "plusminus"
        case .cam: "gearshape.2"
        case .fatigue: "arrow.triangle.2.circlepath"
        case .stackup: "square.3.layers.3d"
        case .sipi: "waveform"
        case .spice: "bolt"
        case .routing: "point.topleft.down.to.point.bottomright.curvepath"
        case .system: "square.grid.3x1.below.line.grid.1x2"
        case .versions: "clock.arrow.circlepath"
        case .console: "terminal"
        }
    }

    /// The screen for this tool. Each domain folder owns its screens.
    @MainActor @ViewBuilder
    var screen: some View {
        switch domain {
        case .real: RealToolScreen(tool: self)
        case .generative: GenerativeToolScreen(tool: self)
        case .mechanical: MechanicalToolScreen(tool: self)
        case .electronics: ElectronicsToolScreen(tool: self)
        case .project: ProjectToolScreen(tool: self)
        }
    }
}
