import Testing
@testable import MetronKit

@Suite struct SamplerTests {
    @Test func ticksThroughTheRustCore() throws {
        let sampler = try Sampler(power: true)
        let topology = sampler.topology()
        let snapshot = try sampler.tick().snapshot

        #expect(snapshot.cores.count == topology.cpus.count)
        #expect(!snapshot.tiers.isEmpty)
        #expect(snapshot.tiers.allSatisfy { !$0.name.isEmpty })
        #expect(snapshot.processCount > 0)

        // Every core belongs to exactly one cluster of its own tier.
        for tier in snapshot.tiers {
            let viaClusters = snapshot.clusters(inTier: tier).flatMap { snapshot.cores(inCluster: $0) }
            #expect(viaClusters.map(\.logicalId) == snapshot.cores(inTier: tier).map(\.logicalId))
        }

        // IOReport may be unavailable; either way the status says so.
        if let reason = snapshot.powerUnavailableReason {
            #expect(snapshot.power == nil, "unavailable: \(reason)")
        } else {
            #expect(snapshot.power != nil)
        }
    }

    @Test func worksWithoutPower() throws {
        let snapshot = try Sampler(power: false).tick().snapshot
        #expect(snapshot.power == nil)
        #expect(snapshot.powerUnavailableReason == "disabled")
    }
}
