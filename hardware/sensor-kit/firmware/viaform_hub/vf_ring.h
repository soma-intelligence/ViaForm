// Frame ring: every sequenced frame the hub made, until overwritten (probe/PROTOCOL.md, section 7).
// Pure C++; the sketch gives it PSRAM, the host test plain memory.
// SPDX-License-Identifier: MIT OR Apache-2.0
#pragma once

#include <stddef.h>
#include <stdint.h>

#include "vf_proto.h"

namespace vf {

// Never more than 32768 frames: half the 16-bit sequence space, so the host unwraps sequence
// numbers without ambiguity.
constexpr uint32_t RING_MAX_FRAMES = 32768;

class Ring {
 public:
  // slots: capacity x MAX_FRAME bytes, lens: capacity entries.
  void init(uint8_t *slots, uint8_t *lens, uint32_t capacity);
  void reset();  // a new session: sequence numbers restart at 0
  // Store a frame; returns its (unwrapped) sequence number. The oldest frame is overwritten
  // when full; overflowed() then says whether it had not been acknowledged.
  uint32_t push(const uint8_t *frame, size_t len);
  // Frame of sequence number seq, or nullptr when not (or no longer) held.
  const uint8_t *get(uint32_t seq, size_t *len) const;
  uint32_t next() const { return next_; }
  uint32_t oldest() const { return next_ - count_; }
  uint32_t capacity() const { return cap_; }
  void ack(uint32_t seq) { if (seq < next_ && (!has_ack_ || seq > acked_)) { acked_ = seq; has_ack_ = true; } }
  bool has_ack() const { return has_ack_; }
  uint32_t acked() const { return acked_; }
  uint32_t unacked() const { return next_ - (has_ack_ ? acked_ + 1 : 0); }
  bool overflowed() const { return overflowed_; }
  // Unwrap a 16-bit sequence number from the host next to next().
  uint32_t unwrap(uint16_t s) const;

 private:
  uint8_t *slots_ = nullptr;
  uint8_t *lens_ = nullptr;
  uint32_t cap_ = 0, next_ = 0, count_ = 0, acked_ = 0;
  bool has_ack_ = false, overflowed_ = false;
};

}  // namespace vf
