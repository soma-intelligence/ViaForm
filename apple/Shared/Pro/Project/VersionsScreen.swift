import SwiftUI
import UniformTypeIdentifiers

/// Versions: the local project history. Stage files and notes, commit, browse the timeline,
/// branch, tag, compare two revisions and read the files of any revision.
struct VersionsScreen: View {
    @State private var model: VersionsModel
    @State private var message = ""
    @State private var importing = false
    @State private var noteSheet = false
    @State private var newBranch: NewBranchRequest?
    @State private var compareOld: String?
    @State private var compareNew: String?
    @State private var comparison: [VersionsModel.Change]?

    /// `projectHistory`: show that project's history, read only. Without it, the app's own repository.
    init(projectHistory: URL? = nil) {
        let m = VersionsModel()
        m.projectHistory = projectHistory
        _model = State(initialValue: m)
    }

    /// The project a history folder (`<Name>.viaform-data/history`) belongs to.
    private var projectName: String {
        guard let h = model.projectHistory else { return "" }
        let folder = h.deletingLastPathComponent().lastPathComponent
        return folder.hasSuffix("-data") ? String(folder.dropLast(5)) : folder
    }

    var body: some View {
        Form {
            if model.opened {
                if model.isReadOnly {
                    Section {
                        Label("Project history (read only): \(projectName)", systemImage: "lock")
                    } footer: {
                        Text("Save adds a version. Check out, branches and tags are not offered here.")
                    }
                }
                repositorySection
                if !model.isReadOnly { nextCommitSection }
                timelineSection
                compareSection
                if !model.isReadOnly { branchesSection }
            } else if model.hasNoHistory {
                Section {
                    Label("Project history (read only): \(projectName)", systemImage: "lock")
                    Text("No versions yet. Save the project to make the first one.")
                        .foregroundStyle(.secondary)
                }
            } else {
                Section {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text("Opening the history")
                    }
                }
            }
            cloudSection
        }
        .formStyle(.grouped)
        .navigationDestination(for: VersionsModel.Revision.self) { rev in
            RevisionDetailView(model: model, revision: rev) { newBranch = NewBranchRequest(at: rev.id) }
        }
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button {
                    Task { await model.refresh() }
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .disabled(!model.opened)
            }
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            switch result {
            case .success(let urls): model.add(urls: urls)
            case .failure(let e): model.error = e.localizedDescription
            }
        }
        .sheet(isPresented: $noteSheet) {
            NoteEditor { title, body in model.addNote(title: title, body: body) }
        }
        .sheet(item: $newBranch) { req in
            NameSheet(title: "New branch", prompt: "Branch name", action: "Create") { name in
                Task { await model.createBranch(name, at: req.at) }
            }
        }
        .alert("History", isPresented: errorShown) {
            Button("OK", role: .cancel) { model.error = nil }
        } message: {
            Text(model.error ?? "")
        }
        .task { if !model.opened { await model.open() } }
    }

    private var errorShown: Binding<Bool> {
        Binding(get: { model.error != nil }, set: { if !$0 { model.error = nil } })
    }

    // MARK: Sections

    private var repositorySection: some View {
        Section {
            LabeledContent("Branch") {
                if model.isReadOnly {
                    Label(model.headLabel, systemImage: "arrow.triangle.branch").lineLimit(1)
                } else {
                Menu {
                    ForEach(model.branches) { b in
                        Button {
                            Task { await model.checkout(b.name) }
                        } label: {
                            if b.current { Label(b.name, systemImage: "checkmark") } else { Text(b.name) }
                        }
                    }
                    Divider()
                    Button("New Branch...", systemImage: "plus") { newBranch = NewBranchRequest(at: nil) }
                } label: {
                    Label(model.headLabel, systemImage: "arrow.triangle.branch")
                        .lineLimit(1)
                }
                }
            }
            LabeledContent("Revisions", value: "\(model.revisions.count)")
            LabeledContent("Folder") {
                Text(model.path.path)
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .textSelection(.enabled)
            }
        } header: {
            Text("Repository")
        } footer: {
            if model.created && !model.isReadOnly { Text("A new history was created in the app's folder.") }
        }
    }

    private var nextCommitSection: some View {
        Section {
            let pending = model.pendingChanges
            if model.working.isEmpty {
                Text("No files yet. Add project files or write a note.")
                    .foregroundStyle(.secondary)
            } else if pending.isEmpty {
                Label("\(model.working.count) files, nothing changed since the last commit", systemImage: "checkmark.circle")
                    .foregroundStyle(.secondary)
            } else {
                ForEach(pending) { c in
                    VersionChangeRow(change: c)
                        .contextMenu {
                            if c.kind != .removed {
                                Button("Remove from Commit", systemImage: "minus.circle", role: .destructive) {
                                    model.remove(c.path)
                                }
                            }
                        }
                }
            }
            HStack {
                Button("Add Files", systemImage: "doc.badge.plus") { importing = true }
                Button("Add Note", systemImage: "note.text.badge.plus") { noteSheet = true }
                Spacer()
                if !model.pendingChanges.isEmpty {
                    Button("Discard", role: .destructive) { model.discardChanges() }
                }
            }
            .buttonStyle(.bordered)
            TextField("Message", text: $message, prompt: Text("What changed"), axis: .vertical)
                .lineLimit(1...4)
            HStack {
                Spacer()
                ProRunButton("Commit") {
                    if await model.commit(message: message) { message = "" }
                }
                .disabled(message.trimmingCharacters(in: .whitespaces).isEmpty || model.working.isEmpty)
            }
        } header: {
            Text("Next commit on \(model.headLabel)")
        } footer: {
            Text("A commit records the whole project: the files of the last commit plus what you add here. Files that are not text are stored as base64.")
        }
    }

    private var timelineSection: some View {
        Section("Timeline") {
            if model.revisions.isEmpty {
                ContentUnavailableView("No commits yet", systemImage: "clock.arrow.circlepath",
                                       description: Text("Your first commit starts the timeline."))
            }
            ForEach(model.revisions) { rev in
                NavigationLink(value: rev) {
                    RevisionRow(revision: rev, tags: model.tags[rev.id] ?? [],
                                branches: model.branches.filter { $0.commit == rev.id }.map(\.name),
                                isHead: rev.id == model.headCommit)
                }
                .contextMenu {
                    if !model.isReadOnly {
                        Button("Check Out", systemImage: "arrow.uturn.backward") { Task { await model.checkout(rev.id) } }
                        Button("New Branch Here", systemImage: "arrow.triangle.branch") { newBranch = NewBranchRequest(at: rev.id) }
                    }
                    Button("Compare with HEAD", systemImage: "arrow.left.arrow.right") {
                        compareOld = rev.id
                        compareNew = model.headCommit
                        Task { comparison = await model.diff(old: rev.id, new: model.headCommit ?? "HEAD") }
                    }
                }
            }
        }
    }

    private var compareSection: some View {
        Section {
            Picker("From", selection: $compareOld) {
                Text("Choose").tag(String?.none)
                ForEach(model.revisions) { r in Text("\(r.short)  \(r.title)").tag(String?.some(r.id)) }
            }
            Picker("To", selection: $compareNew) {
                Text("Choose").tag(String?.none)
                ForEach(model.revisions) { r in Text("\(r.short)  \(r.title)").tag(String?.some(r.id)) }
            }
            HStack {
                Spacer()
                ProRunButton("Compare") {
                    guard let o = compareOld, let n = compareNew else { return }
                    comparison = await model.diff(old: o, new: n)
                }
                .disabled(compareOld == nil || compareNew == nil)
            }
            if let comparison {
                if comparison.isEmpty {
                    Label("Same files in both revisions", systemImage: "equal.circle").foregroundStyle(.secondary)
                } else {
                    ForEach(comparison) { VersionChangeRow(change: $0) }
                }
            }
        } header: {
            Text("Compare")
        }
        .onChange(of: compareOld) { comparison = nil }
        .onChange(of: compareNew) { comparison = nil }
    }

    private var branchesSection: some View {
        Section("Branches") {
            ForEach(model.branches) { b in
                HStack {
                    Image(systemName: b.current ? "checkmark.circle.fill" : "arrow.triangle.branch")
                        .foregroundStyle(b.current ? Color.accentColor : .secondary)
                    Text(b.name)
                    Spacer()
                    Text(b.commit.prefix(8)).font(.caption.monospaced()).foregroundStyle(.secondary)
                }
                .contextMenu {
                    Button("Check Out", systemImage: "arrow.uturn.backward") { Task { await model.checkout(b.name) } }
                        .disabled(b.current)
                    Button("Delete Branch", systemImage: "trash", role: .destructive) { Task { await model.deleteBranch(b.name) } }
                        .disabled(b.current)
                }
            }
            Button("New Branch", systemImage: "plus") { newBranch = NewBranchRequest(at: nil) }
                .disabled(model.revisions.isEmpty)
        }
    }

    private var cloudSection: some View {
        Section {
            Label {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Sync is coming").font(.headline)
                    Text("ViaForm Cloud will keep this history in sync across your Mac and iPad and share projects with your team, with owner, editor and viewer roles. It is a paid option hosted on Azure. Nothing leaves this device today.")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: "icloud").foregroundStyle(.secondary)
            }
            Button("Sign In", systemImage: "person.crop.circle") {}
                .disabled(true)
        } header: {
            Text("Cloud")
        }
    }
}

// MARK: Rows

private struct RevisionRow: View {
    let revision: VersionsModel.Revision
    let tags: [String]
    let branches: [String]
    let isHead: Bool

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: isHead ? "smallcircle.filled.circle.fill" : "circle")
                .foregroundStyle(isHead ? Color.accentColor : .secondary)
                .font(.caption)
            VStack(alignment: .leading, spacing: 4) {
                Text(revision.title).lineLimit(2)
                HStack(spacing: 6) {
                    Text(revision.short).font(.caption.monospaced()).foregroundStyle(.secondary)
                    Text(revision.date, format: .dateTime.day().month().year().hour().minute())
                        .font(.caption).foregroundStyle(.secondary)
                    ForEach(branches, id: \.self) { Pill(text: $0, symbol: "arrow.triangle.branch", tint: .blue) }
                    ForEach(tags, id: \.self) { Pill(text: $0, symbol: "tag", tint: .orange) }
                }
            }
        }
    }
}

private struct Pill: View {
    let text: String
    let symbol: String
    let tint: Color

    var body: some View {
        Label(text, systemImage: symbol)
            .font(.caption2.weight(.medium))
            .labelStyle(.titleAndIcon)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(tint.opacity(0.15), in: Capsule())
            .foregroundStyle(tint)
    }
}

private struct VersionChangeRow: View {
    let change: VersionsModel.Change

    var body: some View {
        HStack {
            Image(systemName: symbol).foregroundStyle(tint)
            Text(change.path).font(.body.monospaced()).lineLimit(1).truncationMode(.middle)
            Spacer()
            Text(label).font(.caption).foregroundStyle(tint)
        }
    }

    private var symbol: String {
        switch change.kind {
        case .added: "plus.circle.fill"
        case .removed: "minus.circle.fill"
        case .modified: "pencil.circle.fill"
        }
    }

    private var tint: Color {
        switch change.kind {
        case .added: .green
        case .removed: .red
        case .modified: .orange
        }
    }

    private var label: LocalizedStringKey {
        switch change.kind {
        case .added: "Added"
        case .removed: "Removed"
        case .modified: "Changed"
        }
    }
}

// MARK: Revision detail

private struct RevisionDetailView: View {
    let model: VersionsModel
    let revision: VersionsModel.Revision
    let branchHere: () -> Void
    @State private var files: [VersionsModel.ProjectFile]?
    @State private var tagSheet = false

    var body: some View {
        Form {
            Section {
                Text(revision.message).textSelection(.enabled)
                LabeledContent("Commit") {
                    Text(revision.id).font(.caption.monospaced()).lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                }
                LabeledContent("Date") { Text(revision.date, format: .dateTime) }
                if !revision.author.isEmpty { LabeledContent("Author", value: revision.author) }
                if let parent = revision.parents.first {
                    LabeledContent("Parent") { Text(parent.prefix(8)).font(.caption.monospaced()) }
                }
                let tags = model.tags[revision.id] ?? []
                if !tags.isEmpty { LabeledContent("Tags", value: tags.joined(separator: ", ")) }
            }
            if !model.isReadOnly {
                Section {
                    HStack {
                        Button("Check Out", systemImage: "arrow.uturn.backward") {
                            Task { await model.checkout(revision.id) }
                        }
                        Button("Tag", systemImage: "tag") { tagSheet = true }
                        Button("Branch", systemImage: "arrow.triangle.branch", action: branchHere)
                    }
                    .buttonStyle(.bordered)
                }
            }
            Section("Files") {
                if let files {
                    if files.isEmpty { Text("No files").foregroundStyle(.secondary) }
                    ForEach(files) { f in
                        NavigationLink {
                            FileContentView(file: f)
                        } label: {
                            HStack {
                                Image(systemName: f.isBase64 || f.binaryBytes != nil ? "doc.zipper" : "doc.text")
                                    .foregroundStyle(.secondary)
                                Text(f.path).font(.body.monospaced()).lineLimit(1).truncationMode(.middle)
                                Spacer()
                                Text(size(f)).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                } else {
                    ProgressView()
                }
            }
        }
        .formStyle(.grouped)
        .navigationTitle(revision.short)
        .sheet(isPresented: $tagSheet) {
            NameSheet(title: "Tag \(revision.short)", prompt: "Tag name", action: "Tag") { name in
                Task { await model.tag(name, rev: revision.id) }
            }
        }
        .task { files = await model.files(at: revision.id) }
    }

    private func size(_ f: VersionsModel.ProjectFile) -> String {
        let bytes: Int
        if let b = f.binaryBytes { bytes = b } else if f.isBase64 { bytes = f.content.count * 3 / 4 } else { bytes = f.content.utf8.count }
        return ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file)
    }
}

private struct FileContentView: View {
    let file: VersionsModel.ProjectFile

    var body: some View {
        Group {
            if file.isBase64 || file.binaryBytes != nil {
                ContentUnavailableView("Binary file", systemImage: "doc.zipper",
                                       description: Text("This file is not text and has no preview."))
            } else {
                ScrollView([.vertical, .horizontal]) {
                    Text(file.content)
                        .font(.system(.callout, design: .monospaced))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding()
                }
            }
        }
        .navigationTitle(file.path)
    }
}

// MARK: Sheets

private struct NewBranchRequest: Identifiable {
    let id = UUID()
    let at: String?
}

private struct NameSheet: View {
    let title: LocalizedStringKey
    let prompt: LocalizedStringKey
    let action: LocalizedStringKey
    let done: (String) -> Void
    @State private var name = ""
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                TextField(prompt, text: $name)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    #endif
                    .onSubmit(submit)
            }
            .formStyle(.grouped)
            .navigationTitle(title)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(action, action: submit).disabled(trimmed.isEmpty)
                }
            }
        }
        .frame(minWidth: 320, minHeight: 160)
    }

    private var trimmed: String { name.trimmingCharacters(in: .whitespaces) }

    private func submit() {
        guard !trimmed.isEmpty else { return }
        done(trimmed)
        dismiss()
    }
}

private struct NoteEditor: View {
    let done: (String, String) -> Void
    @State private var title = ""
    @State private var text = ""
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                TextField("Title", text: $title)
                Section("Note") {
                    TextEditor(text: $text).frame(minHeight: 180)
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Snapshot a note")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add") {
                        done(title, text)
                        dismiss()
                    }
                    .disabled(text.isEmpty)
                }
            }
        }
        .frame(minWidth: 420, minHeight: 360)
    }
}
