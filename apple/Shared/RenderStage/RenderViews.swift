import ImageIO
import SwiftUI

extension Notification.Name {
    /// Opens the Render dialog (Mac) or the Render tab (iPad); object: the `DesignModel`.
    static let vfRenderDialog = Notification.Name("viaform.renderDialog")
    /// Opens the Appearance library; object: the `DesignModel`.
    static let vfAppearanceDialog = Notification.Name("viaform.appearanceDialog")
}

/// The compare divider's geometry, clamped as the engine clamps it (0.05...0.95).
enum RenderCompareGeometry {
    static func clamp(_ p: Double) -> Double { min(max(p, 0.05), 0.95) }
    static func split(width: CGFloat, position: Double) -> CGFloat { width * CGFloat(clamp(position)) }
    static func position(x: CGFloat, width: CGFloat) -> Double { width > 0 ? clamp(Double(x / width)) : 0.5 }
}

/// "Waiting", "Rendering 42 %", "Saved in 2 min 14 s", "Cancelled" or the failure.
func rowStateText(_ e: RenderQueueEntry) -> String {
    switch e.state {
    case .waiting: return String(localized: "Waiting")
    case .running(let phase):
        switch phase {
        case .queued: return String(localized: "Queued")
        case .preparing: return String(localized: "Preparing")
        case .encoding: return String(localized: "Saving")
        case .cancelling: return String(localized: "Cancelling")
        default:
            guard let f = e.fraction else { return String(localized: "Rendering") }
            return String(localized: "Rendering \(Int((f * 100).rounded())) %")
        }
    case .completed:
        guard let s = e.record?.seconds else { return String(localized: "Saved") }
        return String(localized: "Saved in \(renderDuration(s))")
    case .failed(let why): return why
    case .cancelled: return String(localized: "Cancelled")
    }
}

/// "0.4 s", "12 s", "2 min 14 s".
func renderDuration(_ seconds: Double) -> String {
    if seconds < 10 { return String(format: "%.1f s", seconds) }
    let s = Int(seconds.rounded())
    return s < 60 ? "\(s) s" : "\(s / 60) min \(s % 60) s"
}

/// Decodes saved PNGs once per file (the canvas shows full images, the strip thumbnails).
@MainActor
enum RenderImageCache {
    private static var images: [URL: CGImage] = [:]

    static func image(_ url: URL) -> CGImage? {
        if let i = images[url] { return i }
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil), let i = CGImageSourceCreateImageAtIndex(src, 0, nil) else { return nil }
        if images.count > 6 { images.removeAll() }
        images[url] = i
        return i
    }
}

/// The open result over the canvas: the saved image at Fit or Actual size, or two images with
/// the compare divider.
struct RenderResultCanvas: View {
    let queue: RenderQueueModel
    @Environment(\.viaFormTheme) private var theme
    @State private var lastDividerSend = Date.distantPast

    private func image(_ id: UUID?) -> CGImage? {
        guard let id, let r = queue.entry(id)?.record else { return nil }
        return RenderImageCache.image(queue.store.url(of: r.png))
    }

    var body: some View {
        GeometryReader { geo in
            ZStack {
                theme.chromeDeep.opacity(0.96)
                if let pair = queue.comparison, let left = image(pair.left), let right = image(pair.right) {
                    compareView(left, right, size: geo.size)
                } else if let img = image(queue.shown) {
                    single(img, size: geo.size)
                } else {
                    Text("No image").font(VFFont.row).foregroundStyle(theme.inkSecondary)
                }
                VStack {
                    HStack {
                        if let id = queue.shown, let e = queue.entry(id) {
                            Text(e.request.name).font(VFFont.rowEmphasis).foregroundStyle(theme.ink)
                            if queue.isStale(e) {
                                Text("Older design").font(VFFont.caps).foregroundStyle(theme.warning)
                                    .padding(.horizontal, VFSpace.s).padding(.vertical, VFSpace.xxs).vfSurface(.well)
                            }
                        }
                        Spacer()
                    }
                    Spacer()
                }
                .padding(VFSpace.l)
            }
        }
    }

    @ViewBuilder private func single(_ img: CGImage, size: CGSize) -> some View {
        let picture = Image(decorative: img, scale: 1)
        if queue.viewMode == .actual {
            ScrollView([.horizontal, .vertical]) { picture }
        } else {
            picture.resizable().interpolation(.high).aspectRatio(contentMode: .fit).padding(VFSpace.xl)
        }
    }

    private func compareView(_ left: CGImage, _ right: CGImage, size: CGSize) -> some View {
        let fit = fitted(CGSize(width: left.width, height: left.height), in: CGSize(width: size.width - 2 * VFSpace.xl, height: size.height - 2 * VFSpace.xl))
        let x = RenderCompareGeometry.split(width: fit.width, position: queue.divider)
        return ZStack(alignment: .topLeading) {
            Image(decorative: left, scale: 1).resizable().frame(width: fit.width, height: fit.height)
            Image(decorative: right, scale: 1).resizable().frame(width: fit.width, height: fit.height)
                .mask(alignment: .leading) { Rectangle().frame(width: fit.width - x).offset(x: x) }
            Rectangle().fill(theme.accent).frame(width: 2, height: fit.height).offset(x: x - 1)
                .accessibilityLabel(Text("Comparison divider"))
        }
        .frame(width: fit.width, height: fit.height)
        .contentShape(Rectangle())
        .gesture(DragGesture(minimumDistance: 0).onChanged { g in
            guard Date().timeIntervalSince(lastDividerSend) > 0.05 else { return }
            lastDividerSend = Date()
            try? queue.moveDivider(to: RenderCompareGeometry.position(x: g.location.x, width: fit.width))
        })
    }

    private func fitted(_ s: CGSize, in box: CGSize) -> CGSize {
        guard s.width > 0, s.height > 0, box.width > 0, box.height > 0 else { return .zero }
        let k = min(box.width / s.width, box.height / s.height)
        return CGSize(width: s.width * k, height: s.height * k)
    }
}

/// The rendering gallery: one row per render with its thumbnail or progress, size, state, pin
/// and a menu of the result actions.
struct RenderQueueStrip: View {
    let queue: RenderQueueModel
    var compact = false
    @Environment(\.viaFormTheme) private var theme
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: VFSpace.xs) {
            if let error {
                InlineError(error, dismiss: { self.error = nil })
            }
            if queue.entries.isEmpty {
                Text("Use Render to save renderings to your gallery")
                    .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: VFSpace.m) {
                        ForEach(queue.entries.reversed()) { e in row(e) }
                    }
                    .padding(.horizontal, VFSpace.m)
                }
            }
        }
    }

    private var thumb: CGFloat { compact ? 56 : 72 }

    private func row(_ e: RenderQueueEntry) -> some View {
        HStack(spacing: VFSpace.s) {
            ZStack {
                RoundedRectangle(cornerRadius: VFRadius.well).fill(theme.well)
                if let t = e.thumbnail {
                    Image(decorative: t, scale: 1).resizable().aspectRatio(contentMode: .fill)
                        .clipShape(RoundedRectangle(cornerRadius: VFRadius.well))
                } else if e.isActive {
                    ProgressView(value: e.fraction ?? 0).progressViewStyle(.circular).controlSize(.small)
                } else {
                    Image(systemName: "photo").foregroundStyle(theme.inkTertiary)
                }
            }
            .frame(width: thumb * 16 / 9, height: thumb)
            VStack(alignment: .leading, spacing: VFSpace.xxs) {
                HStack(spacing: VFSpace.xs) {
                    Text(e.request.name).font(VFFont.rowEmphasis).foregroundStyle(theme.ink).lineLimit(1)
                    if e.record?.pinned == true { Image(systemName: "pin.fill").font(VFFont.micro).foregroundStyle(theme.accentText) }
                }
                Text("\(e.request.width) x \(e.request.height)").font(VFFont.small).foregroundStyle(theme.inkSecondary)
                Text(rowStateText(e)).font(VFFont.small).foregroundStyle(stateColor(e)).lineLimit(1)
                if e.method == .cpuRaster {
                    Text("CPU preview").font(VFFont.micro).foregroundStyle(theme.inkTertiary)
                }
                if queue.isStale(e) { Text("Older design").font(VFFont.micro).foregroundStyle(theme.warning) }
            }
            .frame(minWidth: 120, alignment: .leading)
        }
        .padding(VFSpace.xs)
        .background(queue.shown == e.id ? theme.selection : .clear, in: RoundedRectangle(cornerRadius: VFRadius.well))
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { act { try queue.show(e.id) } }
        .contextMenu { menu(e) }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text("\(e.request.name), \(e.request.width) by \(e.request.height), \(rowStateText(e))"))
        .accessibilityAction(named: Text("Open")) { act { try queue.show(e.id) } }
    }

    private func stateColor(_ e: RenderQueueEntry) -> Color {
        if case .failed = e.state { return theme.danger }
        return theme.inkSecondary
    }

    @ViewBuilder private func menu(_ e: RenderQueueEntry) -> some View {
        if e.isActive {
            Button("Cancel") { queue.cancel(e.id) }
        } else if e.record != nil {
            Button("Open") { act { try queue.show(e.id) } }
            Button("Compare With Shown") {
                act { if let s = queue.shown { try queue.compare(s, e.id) } }
            }
            .disabled(RenderMenuItems.compareRefusal(queue, e) != nil)
            .help(RenderMenuItems.compareRefusal(queue, e) ?? "")
            Button(e.record?.pinned == true ? "Unpin" : "Pin") { act { try queue.pin(e.id, !(e.record?.pinned ?? false)) } }
            ForEach(RenderMenuItems.files(queue, e), id: \.title) { item in fileItem(item, e) }
            #if os(macOS)
            Button("Show in Finder") {
                if let r = e.record { NSWorkspace.shared.activateFileViewerSelecting([queue.store.url(of: r.png)]) }
            }
            #endif
            Divider()
            Button("Discard", role: .destructive) { act { try queue.discard(e.id) } }
        } else {
            Button("Remove", role: .destructive) { act { try queue.discard(e.id) } }
        }
    }

    /// Export on the Mac, Share on the iPad; a disabled item says why.
    @ViewBuilder private func fileItem(_ item: RenderMenuFileItem, _ e: RenderQueueEntry) -> some View {
        switch item.action {
        case .share(let url)?:
            ShareLink(item: url) { Label(item.title, systemImage: "square.and.arrow.up") }
        case .export(let format)?:
            #if os(macOS)
            Button(item.title) { RenderExportPanel.run(queue, e.id, format) { error = $0 } }
            #else
            let _ = format
            EmptyView()
            #endif
        case nil:
            Button {} label: {
                Text(item.title)
                #if os(iOS)
                if let why = item.help { Text(why) }
                #endif
            }
            .disabled(true)
            .help(item.help ?? "")
        }
    }

    private func act(_ f: () throws -> Void) {
        do { try f(); error = nil } catch { self.error = error.localizedDescription }
    }
}

/// One file item of a gallery row's menu: what it does (nil when it is disabled) and, when
/// disabled, why.
struct RenderMenuFileItem: Equatable {
    enum Action: Equatable {
        /// The Mac exports through the engine to a place the user picks.
        case export(RenderExportFormat)
        /// The iPad shares the saved file (Files, AirDrop, Mail).
        case share(URL)
    }

    let title: String
    let action: Action?
    let help: String?
}

/// The file items of a finished render's menu. The Mac exports PNG and EXR through the engine
/// (results of this session); the iPad, which has no save panel, shares the saved PNG and EXR.
@MainActor
enum RenderMenuItems {
    static var noEXR: String { String(localized: "No EXR master: turn on Keep EXR master before rendering (GPU renderer).") }
    static var earlierSession: String { String(localized: "From an earlier session: use Show in Finder.") }

    /// Why Compare With Shown is disabled for this row; nil when it can compare.
    static func compareRefusal(_ q: RenderQueueModel, _ e: RenderQueueEntry) -> String? {
        guard let shown = q.shown else { return String(localized: "Open a render first, then compare another with it.") }
        if shown == e.id { return String(localized: "This render is the one shown.") }
        if !q.canEngineAct(e.id) || !q.canEngineAct(shown) { return String(localized: "Only renders made since ViaForm opened can be compared.") }
        return nil
    }

    static func files(_ q: RenderQueueModel, _ e: RenderQueueEntry) -> [RenderMenuFileItem] {
        guard let r = e.record else { return [] }
        #if os(macOS)
        let live = e.job.map(q.retained.contains) ?? false
        let exrWhy = r.exr == nil ? noEXR : (live ? nil : earlierSession)
        return [
            RenderMenuFileItem(title: String(localized: "Export PNG..."), action: live ? .export(.png) : nil, help: live ? nil : earlierSession),
            RenderMenuFileItem(title: String(localized: "Export EXR..."), action: exrWhy == nil ? .export(.exr) : nil, help: exrWhy),
        ]
        #else
        return [
            RenderMenuFileItem(title: String(localized: "Share PNG"), action: .share(q.store.url(of: r.png)), help: nil),
            RenderMenuFileItem(title: String(localized: "Share EXR"), action: r.exr.map { .share(q.store.url(of: $0)) },
                               help: r.exr == nil ? noEXR : nil),
        ]
        #endif
    }
}

#if os(macOS)
/// Export through the engine to a place the user picks; asks before replacing a file.
@MainActor
enum RenderExportPanel {
    static func run(_ queue: RenderQueueModel, _ id: UUID, _ format: RenderExportFormat, failed: @escaping (String?) -> Void) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "\(queue.entry(id)?.request.name ?? "Render").\(format.rawValue)"
        // The panel asks before replacing an existing file, so a confirmed path overwrites.
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do { try queue.export(id, to: url, format: format, overwrite: true); failed(nil) } catch { failed(error.localizedDescription) }
    }
}
#endif

/// Image size, quality, EXR master and sky, and the Render button.
struct RenderSettingsForm: View {
    @Binding var request: RenderRequest
    let host: RenderHostState
    let onRender: () -> Void
    @Environment(\.viaFormTheme) private var theme

    private var problem: String? {
        if host.gpu == .preparing, !RenderRequest.fitsCPU(width: request.width, height: request.height) {
            return String(localized: "Preparing GPU renderer...")
        }
        if case .failure(let e) = request.startParams(gpuReady: host.gpuReady) { return e.localizedDescription }
        return nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: VFSpace.m) {
            TextField("Name", text: $request.name).vfField()
            VFCaption("Image size")
            Menu {
                ForEach(RenderRequest.sizePresets, id: \.0) { p in
                    Button(p.0) { request.width = p.1; request.height = p.2 }
                }
            } label: {
                Text(RenderRequest.sizePresets.first { $0.1 == request.width && $0.2 == request.height }?.0 ?? String(localized: "Custom"))
            }
            .menuStyle(.vfPill)
            HStack {
                TextField("Width", value: $request.width, format: .number).vfField()
                Text("x").foregroundStyle(theme.inkSecondary)
                TextField("Height", value: $request.height, format: .number).vfField()
            }
            .onChange(of: request.width) { _, v in request.width = min(max(v, 1), 8192) }
            .onChange(of: request.height) { _, v in request.height = min(max(v, 1), 8192) }
            VFCaption("Render quality")
            VFMenuPicker("Samples", selection: $request.samples, items: RenderRequest.samplePresets) { String(localized: "\($0) samples") }
                .disabled(!host.gpuReady)
            Toggle("Keep EXR master", isOn: $request.linearEXR).toggleStyle(.vfSwitch).disabled(!host.gpuReady)
            VFCaption("Environment")
            VFSegmented("Environment", selection: $request.environment, title: { $0.label })
            Text(host.gpuReady ? String(localized: "Renderer: Local GPU") : String(localized: "Renderer: CPU preview, no EXR"))
                .font(VFFont.small).foregroundStyle(theme.inkSecondary)
            if let problem {
                Text(problem).font(VFFont.small).foregroundStyle(theme.warning)
            }
            Button("Render", action: onRender).buttonStyle(.vfPrimary).disabled(problem != nil)
        }
    }
}

/// The library browser: search and a grid of swatches.
struct RenderMaterialGrid: View {
    let library: RenderLibraryModel
    let apply: (RenderMaterial) -> Void
    @Environment(\.viaFormTheme) private var theme

    var body: some View {
        @Bindable var library = library
        VStack(alignment: .leading, spacing: VFSpace.m) {
            TextField("Search materials", text: $library.query).vfField()
                .onSubmit { library.reload() }
            if let e = library.error { Text(e).font(VFFont.small).foregroundStyle(theme.warning) }
            ScrollView {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 72), spacing: VFSpace.m)], spacing: VFSpace.m) {
                    ForEach(library.items) { m in
                        Button { apply(m) } label: {
                            VStack(spacing: VFSpace.xxs) {
                                let c = library.swatch(m)
                                RoundedRectangle(cornerRadius: VFRadius.well)
                                    .fill(c.map { Color(red: Double($0.x), green: Double($0.y), blue: Double($0.z)) } ?? Color.gray)
                                    .frame(height: 56)
                                Text(m.name).font(VFFont.micro).foregroundStyle(theme.ink).lineLimit(2).multilineTextAlignment(.center)
                            }
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(Text(m.name))
                        .onAppear { if m == library.items.last, library.nextOffset != nil { library.loadMore() } }
                    }
                }
            }
        }
        .onAppear { if library.items.isEmpty { library.reload() } }
    }
}
