// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>
//
// An engine in a loop that gets faster, around the head of a listener.
//
//     cargo rustc --release --features c-api --crate-type staticlib
//     swiftc -I include -L target/release examples/player.swift -o target/swift_player

import CDspr

/// A sound in memory that one voice plays in a loop, heard from any side.
final class Engine {
    private let recording, player, ears: OpaquePointer

    /// `fastest` is the highest speed that will be asked for. This allocates.
    init?(_ sound: [Float], fastest: Double) {
        let recording = sound.withUnsafeBufferPointer { samples in
            var all = dspr_sound(samples: samples.baseAddress, length: samples.count, loop_start: 0, loop_end: samples.count)
            return dspr_recording_new(&all, fastest)
        }
        // Quality 3 is DSPR_GOOD, head 0 the KU 100.
        guard let recording, let player = dspr_player_new(1, 3, 1.0), let ears = dspr_ears_new(1, 48000, 0) else { return nil }
        (self.recording, self.player, self.ears) = (recording, player, ears)
    }
    deinit {
        dspr_ears_free(ears)
        dspr_player_free(player)
        dspr_recording_free(recording)
    }

    /// Speed and direction (right, up, front) go to these values over the next `samples`.
    func move(speed: Double, toward: (Double, Double, Double), gain: Float, samples: UInt32) {
        var toward = toward
        dspr_player_move_to(player, 0, speed, samples)
        dspr_ears_move_to(ears, 0, &toward, gain, samples)
    }

    /// Adds to a stereo sum, left and right in turn. `voice` has room for half as many samples. Nothing is allocated here.
    func add(to stereo: inout [Float], voice: inout [Float]) {
        let count = min(voice.count, stereo.count / 2)
        withUnsafePointer(to: Optional(recording)) { dspr_player_process(player, $0, &voice, count) }
        dspr_ears_add(ears, voice, &stereo, count)
    }

    var sample: Double { dspr_recording_sample_at(recording, dspr_player_place(player, 0)) }
}

let sound = (0..<4801).map { Float($0 * 40 % 4801) / 4801 - 0.5 }
let engine = Engine(sound, fastest: 4.7)!
engine.move(speed: 1, toward: (-1, 0, 0.2), gain: 0.5, samples: 0)
engine.move(speed: 4.7, toward: (-1, 0, 0.2), gain: 0.5, samples: 48000)
var voice = [Float](repeating: 0, count: 256)
var levels: (Float, Float) = (0, 0)
for _ in 0..<200 {
    var stereo = [Float](repeating: 0, count: 512)
    engine.add(to: &stereo, voice: &voice)
    for n in 0..<256 {
        levels.0 += stereo[2 * n] * stereo[2 * n]
        levels.1 += stereo[2 * n + 1] * stereo[2 * n + 1]
    }
}
print("the engine is at sample \(engine.sample); energy left \(levels.0), right \(levels.1)")
precondition(levels.0 > 2 * levels.1 && levels.1 > 0)
