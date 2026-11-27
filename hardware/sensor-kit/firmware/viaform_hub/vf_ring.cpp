// SPDX-License-Identifier: MIT OR Apache-2.0
#include "vf_ring.h"

#include <string.h>

namespace vf {

void Ring::init(uint8_t *slots, uint8_t *lens, uint32_t capacity) {
  slots_ = slots;
  lens_ = lens;
  cap_ = capacity > RING_MAX_FRAMES ? RING_MAX_FRAMES : capacity;
  reset();
}

void Ring::reset() {
  next_ = count_ = acked_ = 0;
  has_ack_ = overflowed_ = false;
}

uint32_t Ring::push(const uint8_t *frame, size_t len) {
  if (len > MAX_FRAME) len = MAX_FRAME;
  if (count_ == cap_) {
    uint32_t old = next_ - count_;
    if (!has_ack_ || old > acked_) overflowed_ = true;
    count_--;
  }
  uint32_t slot = next_ % cap_;
  memcpy(slots_ + (size_t)slot * MAX_FRAME, frame, len);
  lens_[slot] = (uint8_t)len;
  count_++;
  return next_++;
}

const uint8_t *Ring::get(uint32_t seq, size_t *len) const {
  if (seq >= next_ || seq < next_ - count_) return nullptr;
  uint32_t slot = seq % cap_;
  *len = lens_[slot];
  return slots_ + (size_t)slot * MAX_FRAME;
}

uint32_t Ring::unwrap(uint16_t s) const {
  uint32_t ref = next_;
  uint32_t base = ref & ~0xFFFFu;
  uint32_t best = base | s;
  uint32_t cands[3] = {base >= 0x10000u ? (base - 0x10000u) | s : best, best, (base + 0x10000u) | s};
  uint32_t best_d = 0xFFFFFFFFu;
  for (uint32_t c : cands) {
    uint32_t d = c > ref ? c - ref : ref - c;
    if (d < best_d) { best_d = d; best = c; }
  }
  return best;
}

}  // namespace vf
