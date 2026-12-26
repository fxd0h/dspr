// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>
//
// A stereo compressor on two buffers, as an audio unit gets them.
//
//     cargo rustc --release --features c-api --crate-type staticlib
//     swiftc -I include -L target/release examples/example.swift -o target/swift_example

import CDspr

/// Owns an effect of the C interface.
final class Effect {
    let handle: OpaquePointer
    init?(_ handle: OpaquePointer?) {
        guard let handle else { return nil }
        self.handle = handle
    }
    deinit { dspr_free(handle) }

    /// One buffer for each voice. Nothing is allocated here.
    func process(_ left: UnsafeMutableBufferPointer<Float>, _ right: UnsafeMutableBufferPointer<Float>) {
        withUnsafeTemporaryAllocation(of: UnsafeMutablePointer<Float>?.self, capacity: 2) { voices in
            voices[0] = left.baseAddress
            voices[1] = right.baseAddress
            dspr_process_planar(handle, voices.baseAddress, min(left.count, right.count))
        }
    }
}

let settings = dspr_compressor_settings(threshold: -20, ratio: 4, knee: 0, attack: 0.005, release: 0.2, makeup: 0)
let compressor = Effect(dspr_compressor_new(2, 48000, settings))!
dspr_link(compressor.handle, true)

var left = [Float](repeating: 1.0, count: 4800)
var right = [Float](repeating: 0.1, count: 4800)
left.withUnsafeMutableBufferPointer { l in right.withUnsafeMutableBufferPointer { r in compressor.process(l, r) } }
print("left 1.0 became \(left[4799]), right 0.1 became \(right[4799])")
precondition(abs(left[4799] - 0.1778) < 0.001 && abs(right[4799] - 0.01778) < 0.0001)
