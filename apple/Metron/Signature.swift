import Foundation
import MetronKit
import Security
import SwiftUI

/// Who signed a program, as its file on disk says. Nothing here uses the
/// network, so it says nothing about notarization, nor whether Apple has
/// withdrawn a certificate.
struct Signature: Equatable, Sendable {
    enum Signer: Equatable, Sendable {
        /// Part of macOS.
        case apple
        case appStore(team: String?)
        /// "Example Inc. (ABCDE12345)".
        case developer(String)
        /// Another certificate from Apple, such as one for development.
        case other(String)
        /// A certificate Apple didn't issue. Its name can be anything.
        case unverified(String)
        /// Signed without a certificate, as builds on a Mac are.
        case unknown
        case unsigned
    }

    var signer: Signer
    var identifier: String?
    /// Nil where it says nothing: macOS protects its own programs another way.
    var hardenedRuntime: Bool?
    var isSandboxed = false

    var signedBy: String {
        switch signer {
        case .apple: "Apple, part of macOS"
        case .appStore(let team): "App Store" + (team.map { " (team \($0))" } ?? "")
        case .developer(let name): "Developer ID: \(name)"
        case .other(let name): name
        case .unverified(let name): "Not verified: “\(name)”"
        case .unknown: "Developer unknown"
        case .unsigned: "Not signed"
        }
    }

    /// Apple can, for the certificates it issues to others.
    var canBeWithdrawn: Bool {
        switch signer {
        case .appStore, .developer, .other: true
        case .apple, .unverified, .unknown, .unsigned: false
        }
    }

    var help: String {
        switch signer {
        case .apple: "It came with macOS."
        case .appStore: "Apple signed it for the App Store."
        case .developer: "Apple gave this developer the certificate it is signed with."
        case .other: "Apple issued this certificate, but not for the App Store or for a Developer ID."
        case .unverified: "Apple didn't issue this certificate, so anyone could have made one with this name."
        case .unknown: "It is signed, but without a certificate that says by whom. That is normal for what was built on this Mac, and for Metron."
        case .unsigned: "Nothing says who made it."
        }
    }
}

/// Reads signatures away from the main thread and remembers them until the
/// file changes.
actor SignatureReader {
    static let shared = SignatureReader()

    private struct Known {
        var changed: Date?
        var signature: Signature?
    }
    private var known: [String: Known] = [:]

    /// Nil when there is no such file, or it can't be read.
    func signature(of path: String) -> Signature? {
        let changed = Self.changed(path)
        if let known = known[path], known.changed == changed { return known.signature }
        if known.count > 500 { known = [:] }
        let signature = Self.read(path)
        known[path] = Known(changed: changed, signature: signature)
        return signature
    }

    private static func changed(_ path: String) -> Date? {
        // An app's folder keeps its date when only its program is replaced.
        let info = path + "/Contents/_CodeSignature/CodeResources"
        let file = FileManager.default.fileExists(atPath: info) ? info : path
        return (try? FileManager.default.attributesOfItem(atPath: file))?[.modificationDate] as? Date
    }

    // MARK: Reading

    private static let noNetwork = SecCSFlags(rawValue: 1 << 29) // kSecCSNoNetworkAccess

    private static func code(_ path: String) -> SecStaticCode? {
        var code: SecStaticCode?
        let url = URL(fileURLWithPath: path) as CFURL
        return SecStaticCodeCreateWithPath(url, [], &code) == errSecSuccess ? code : nil
    }

    nonisolated static func read(_ path: String) -> Signature? {
        guard let code = code(path) else { return nil }
        var copied: CFDictionary?
        let wanted = SecCSFlags(rawValue: kSecCSSigningInformation | kSecCSRequirementInformation)
        guard SecCodeCopySigningInformation(code, wanted, &copied) == errSecSuccess,
              let info = copied as? [CFString: Any] else { return nil }
        guard let identifier = info[kSecCodeInfoIdentifier] as? String else { return Signature(signer: .unsigned) }

        let flags = (info[kSecCodeInfoFlags] as? NSNumber)?.uint32Value ?? 0
        let entitlements = info[kSecCodeInfoEntitlementsDict] as? [String: Any]
        let signer = signer(code, info)
        return Signature(
            signer: signer, identifier: identifier,
            hardenedRuntime: signer == .apple ? nil : flags & SecCodeSignatureFlags.runtime.rawValue != 0,
            isSandboxed: entitlements?["com.apple.security.app-sandbox"] as? Bool == true
        )
    }

    private static func signer(_ code: SecStaticCode, _ info: [CFString: Any]) -> Signature.Signer {
        /// Whether the certificates are what they say, up to Apple's own.
        func meets(_ text: String) -> Bool {
            var requirement: SecRequirement?
            guard SecRequirementCreateWithString(text as CFString, [], &requirement) == errSecSuccess else { return false }
            // Its files aren't read: that takes seconds for a big app.
            let quick = SecCSFlags(rawValue: kSecCSDoNotValidateExecutable | kSecCSDoNotValidateResources)
            return SecStaticCodeCheckValidity(code, quick.union(noNetwork), requirement) == errSecSuccess
        }
        let certificates = info[kSecCodeInfoCertificates] as? [SecCertificate] ?? []
        guard let first = certificates.first else { return .unknown }
        let name = SecCertificateCopySubjectSummary(first) as String? ?? "Unknown certificate"
        if meets("anchor apple") { return .apple }
        // The marks Apple puts into the two kinds of certificate.
        if meets("anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.9]") {
            return .appStore(team: info[kSecCodeInfoTeamIdentifier] as? String)
        }
        if meets("anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13]") {
            let kind = "Developer ID Application: "
            return .developer(name.hasPrefix(kind) ? String(name.dropFirst(kind.count)) : name)
        }
        return meets("anchor apple generic") ? .other(name) : .unverified(name)
    }

    // MARK: Checking everything

    /// Compares every file of the program with its signature, as strictly as
    /// macOS does before it opens a download. Nil when all match, else why not.
    nonisolated static func problem(with path: String) -> String? {
        guard let code = code(path) else { return "It can't be read." }
        let all = SecCSFlags(rawValue: kSecCSCheckAllArchitectures | kSecCSCheckNestedCode | kSecCSStrictValidate)
        let status = SecStaticCodeCheckValidity(code, all.union(noNetwork), nil)
        guard status != errSecSuccess else { return nil }
        return SecCopyErrorMessageString(status, nil) as String? ?? "Error \(status)"
    }
}

extension EnvironmentValues {
    /// Made-up signatures by path, for the pictures in the tests.
    @Entry var knownSignatures: [String: Signature] = [:]
}

/// Who signed the selected program. Hidden until it is read, and when there is
/// no such file any more.
struct SignatureSection: View {
    let path: String
    @State private var read: Signature?
    @State var check: Check?
    @Environment(\.knownSignatures) private var known

    enum Check: Equatable {
        case running, fine
        case problem(String)
    }

    var body: some View {
        let signature = known[path] ?? read
        VStack(alignment: .leading, spacing: 4) {
            if let signature {
                HStack {
                    Text("Signature").font(.headline)
                        .help("Of the program's file on disk, which may have been replaced since this process started")
                    Spacer()
                    if signature.signer != .unsigned {
                        Button("Check All Files", action: checkAll)
                            .disabled(check == .running)
                            .help("Compares every file of the program with its signature. Takes a second for most apps and minutes for the biggest.")
                    }
                }
                .controlSize(.small)
                Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 12, verticalSpacing: 3) {
                    item("Signed by", signature.signedBy).help(signature.help)
                    if let identifier = signature.identifier { item("Identifier", identifier) }
                    if let hardened = signature.hardenedRuntime {
                        item("Hardened", hardened ? "Yes" : "No")
                            .help("The hardened runtime: other programs can't put their code into it")
                    }
                    if signature.identifier != nil {
                        item("Sandbox", signature.isSandboxed ? "Yes" : "No")
                            .help("In a sandbox it only gets at what it was given access to")
                    }
                }
                .font(.callout)
                if let check { result(check) }
                if signature.canBeWithdrawn {
                    Text("Metron asks nobody on the network, so it can't tell whether Apple has withdrawn this signature.")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .task(id: path) {
            if known[path] == nil { read = await SignatureReader.shared.signature(of: path) }
        }
    }

    @ViewBuilder private func result(_ check: Check) -> some View {
        switch check {
        case .running:
            HStack(spacing: 6) {
                ProgressView().controlSize(.mini)
                Text("Checking…")
            }
            .font(.caption)
            .foregroundStyle(.secondary)
        case .fine:
            Label("Every file matches the signature.", systemImage: "checkmark.circle.fill")
                .font(.caption)
                .foregroundStyle(.green)
        case .problem(let why):
            Label("Its files don't match the signature: \(why)", systemImage: "exclamationmark.triangle.fill")
                .font(.caption)
                .foregroundStyle(.red)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func checkAll() {
        check = .running
        Task {
            let problem = await Task.detached(priority: .utility) { [path] in SignatureReader.problem(with: path) }.value
            check = problem.map(Check.problem) ?? .fine
        }
    }

    private func item(_ label: String, _ value: String) -> some View {
        GridRow {
            Text(label).foregroundStyle(.secondary)
            Text(value).textSelection(.enabled)
        }
    }
}
