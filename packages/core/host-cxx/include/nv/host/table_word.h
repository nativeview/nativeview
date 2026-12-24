/* NV host runtime: word-table field decoding & encoding (C11 + constexpr C++20).
 *
 * A table row is `words` little-endian `u32`s. Generated per-table data supplies one
 * `NvFieldSpec {word, shift, bits, kind, opt, val_word, explicit_bit, inherits}` per field;
 * these helpers turn row words into typed values (required, optional, 64-bit, GridLine,
 * inherited explicit masks, and per-table `EventSet` words) exactly like Rust `nativeview_store`.
 */
#ifndef NV_HOST_TABLE_WORD_H
#define NV_HOST_TABLE_WORD_H

#include "api.h"
#include "../generated/nv_abi.generated.h"

/* Mirrors Rust `nativeview_abi::table::FieldKind` (`#[repr(u8)]`). */
typedef enum NvFieldKind {
  NV_FIELD_U32 = 0,
  NV_FIELD_I32 = 1,
  NV_FIELD_F32 = 2,
  NV_FIELD_BOOL = 3,
  NV_FIELD_ENUM = 4,
  NV_FIELD_COLOR = 5,
  NV_FIELD_LENGTH = 6,
  NV_FIELD_STR = 7,
  NV_FIELD_RESOURCE = 8,
  NV_FIELD_NODE = 9,
  NV_FIELD_U64 = 10,
  NV_FIELD_I64 = 11,
  NV_FIELD_F64 = 12,
  NV_FIELD_GRID_LINE = 13
} NvFieldKind;

/* Mirrors Rust `nativeview_abi::table::OptEncoding` (`#[repr(u8)]`). */
typedef enum NvOptEncoding {
  NV_OPT_REQUIRED = 0,
  NV_OPT_ZERO_NICHE = 1,
  NV_OPT_BIT0_PRESENT = 2,
  NV_OPT_PLUS_ONE = 3,
  NV_OPT_TAG_XOR = 4,
  NV_OPT_WIDE_BIT = 5
} NvOptEncoding;

#define NV_NO_VAL_WORD 0xFFu
#define NV_NO_EXPLICIT_BIT 0xFFu
#define NV_NO_EVENTS_WORD 0xFFu

/* One field of a table row (matches `nv_tables.generated.h` 8-byte initializer layout). */
typedef struct NvFieldSpec {
  uint8_t word;         /* first word (for `NV_OPT_WIDE_BIT`, word holding the 1-bit presence flag) */
  uint8_t shift;        /* bit offset inside `word` */
  uint8_t bits;         /* bit width inside `word` (32 = whole word; 2-word kinds span 2 words; 1 for `WideBit`) */
  uint8_t kind;         /* NvFieldKind */
  uint8_t opt;          /* NvOptEncoding */
  uint8_t val_word;     /* value word for `NV_OPT_WIDE_BIT`, else `NV_NO_VAL_WORD` */
  uint8_t explicit_bit; /* bit `0..31` in word 0 on inherited tables, else `NV_NO_EXPLICIT_BIT` */
  uint8_t inherits;     /* 1 when an unset field on an inherited table resolves from the parent row, else 0 */
} NvFieldSpec;

/* Mirrors Rust `nativeview_abi::table::TableDesc` (without per-field metadata): everything an `NV02`
 * `DeclareTables` entry carries. Generated per table as `NV_TABLE_<NAME>_DESC`. */
typedef struct NvTableDesc {
  uint64_t key;
  uint64_t schema_hash;
  const char* name; /* UTF-8, not NUL-terminated in the wire; `name_len` bytes */
  uint32_t name_len;
  uint8_t storage; /* 0 = dense, 1 = sparse */
  uint16_t flags;  /* `table_flags` bits */
  uint8_t words;                /* row width, 1..=32 */
  uint8_t realization_priority; /* 0 = modifier, 1..=255 = realizing component priority */
  uint32_t str_words;          /* bit `i`: word `i` starts a two-word `Str` */
  uint32_t resource_words;     /* bit `i`: word `i` holds a `ResourceId` */
  const uint32_t* defaults;    /* `words` entries */
  const uint8_t* word_effects; /* `words` entries */
} NvTableDesc;

/* Mirrors Rust `nativeview_store::Length`: f32 bits with a 2-bit primary tag (`00` px, `01` %, `10` ext)
 * and 6-bit sub-tags under `10` (`auto`, `cqw`–`cqb`, `vw`–`vmax`, `min-content`, `max-content`,
 * `fit-content`, `calc`). */
typedef enum NvLengthUnit {
  NV_LENGTH_POINTS = 0,
  NV_LENGTH_PERCENT = 1,
  NV_LENGTH_AUTO = 2,
  NV_LENGTH_CQW = 3,
  NV_LENGTH_CQH = 4,
  NV_LENGTH_CQI = 5,
  NV_LENGTH_CQB = 6,
  NV_LENGTH_VW = 7,
  NV_LENGTH_VH = 8,
  NV_LENGTH_DVH = 9,
  NV_LENGTH_SVH = 10,
  NV_LENGTH_LVH = 11,
  NV_LENGTH_VMIN = 12,
  NV_LENGTH_VMAX = 13,
  NV_LENGTH_MIN_CONTENT = 14,
  NV_LENGTH_MAX_CONTENT = 15,
  NV_LENGTH_FIT_CONTENT = 16,
  NV_LENGTH_CALC = 17
} NvLengthUnit;

/* Mirrors Rust `nativeview_store::GridLine`: 16-bit CSS Grid line placement (`Auto`, `Line`, `Span`). */
typedef enum NvGridLineKind {
  NV_GRID_LINE_AUTO = 0,
  NV_GRID_LINE_LINE = 1,
  NV_GRID_LINE_SPAN = 2
} NvGridLineKind;

typedef struct NvGridLine {
  uint8_t kind;  /* NvGridLineKind */
  int16_t line;  /* valid when `kind == NV_GRID_LINE_LINE` (`-8192..=8191`) */
  uint16_t span; /* valid when `kind == NV_GRID_LINE_SPAN` (`0..=16383`) */
} NvGridLine;

#define NV_MAX_TABLE_WORDS 32u
#define NV_GRID_LINE_TAG_SHIFT 14u
#define NV_GRID_LINE_TAG_NICHE 0xC000u
#define NV_GRID_LINE_PAYLOAD_MASK 0x3FFFu
#define NV_GRID_LINE_MIN_LINE (-8192)
#define NV_GRID_LINE_MAX_LINE 8191
#define NV_GRID_LINE_MAX_SPAN 16383u

/* 1 when `kind` spans two consecutive 32-bit words (`Str`, `U64`, `I64`, `F64`). */
NV_INLINE int nv_field_is_two_word(uint8_t kind) {
  return kind == (uint8_t)NV_FIELD_STR || kind == (uint8_t)NV_FIELD_U64 ||
         kind == (uint8_t)NV_FIELD_I64 || kind == (uint8_t)NV_FIELD_F64;
}

/* Field bits of `word` (unsigned). */
NV_INLINE uint32_t nv_field_bits(uint32_t word, NvFieldSpec f) {
  return nv_bits_extract(word, f.shift, f.bits);
}

/* Field bits of `word` as two's-complement `i32` (sign-extended from `bits`). */
NV_INLINE int32_t nv_field_i32(uint32_t word, NvFieldSpec f) {
  return nv_bits_sign_extend(nv_field_bits(word, f), f.bits);
}

/* Primary tag `11` normalizes to `auto`, so every bit pattern is valid. */
NV_INLINE NvLengthUnit nv_length_unit(uint32_t word) {
  const uint32_t tag = word & NV_LENGTH_TAG_MASK;
  if (tag == NV_LENGTH_TAG_POINTS) return NV_LENGTH_POINTS;
  if (tag == NV_LENGTH_TAG_PERCENT) return NV_LENGTH_PERCENT;
  if (tag != NV_LENGTH_TAG_EXT) return NV_LENGTH_AUTO;
  switch (word & NV_LENGTH_EXT_MASK) {
    case NV_LENGTH_EXT_CQW: return NV_LENGTH_CQW;
    case NV_LENGTH_EXT_CQH: return NV_LENGTH_CQH;
    case NV_LENGTH_EXT_CQI: return NV_LENGTH_CQI;
    case NV_LENGTH_EXT_CQB: return NV_LENGTH_CQB;
    case NV_LENGTH_EXT_VW: return NV_LENGTH_VW;
    case NV_LENGTH_EXT_VH: return NV_LENGTH_VH;
    case NV_LENGTH_EXT_DVH: return NV_LENGTH_DVH;
    case NV_LENGTH_EXT_SVH: return NV_LENGTH_SVH;
    case NV_LENGTH_EXT_LVH: return NV_LENGTH_LVH;
    case NV_LENGTH_EXT_VMIN: return NV_LENGTH_VMIN;
    case NV_LENGTH_EXT_VMAX: return NV_LENGTH_VMAX;
    case NV_LENGTH_EXT_MIN_CONTENT: return NV_LENGTH_MIN_CONTENT;
    case NV_LENGTH_EXT_MAX_CONTENT: return NV_LENGTH_MAX_CONTENT;
    case NV_LENGTH_EXT_FIT_CONTENT: return NV_LENGTH_FIT_CONTENT;
    case NV_LENGTH_EXT_CALC: return NV_LENGTH_CALC;
    default: return NV_LENGTH_AUTO;
  }
}

/* Raw `f32` bits of a length's magnitude (tag/sub-tag bits cleared; `auto`/keywords/`calc` decode to 0). */
NV_INLINE uint32_t nv_length_value_bits(uint32_t word) {
  const uint32_t tag = word & NV_LENGTH_TAG_MASK;
  if (tag == NV_LENGTH_TAG_POINTS || tag == NV_LENGTH_TAG_PERCENT) return word & ~NV_LENGTH_TAG_MASK;
  if (tag == NV_LENGTH_TAG_EXT) {
    const uint32_t ext = word & NV_LENGTH_EXT_MASK;
    if (ext != NV_LENGTH_EXT_AUTO && ext != NV_LENGTH_EXT_MIN_CONTENT &&
        ext != NV_LENGTH_EXT_MAX_CONTENT && ext != NV_LENGTH_EXT_CALC) {
      return word & ~NV_LENGTH_EXT_MASK;
    }
  }
  return 0u;
}

/* Decodes a 16-bit packed `GridLine` word (unused tag `11` normalizes to `Auto`). */
NV_INLINE NvGridLine nv_grid_line_decode(uint32_t bits) {
  const uint32_t tag = (bits >> NV_GRID_LINE_TAG_SHIFT) & 3u;
  const uint32_t payload = bits & NV_GRID_LINE_PAYLOAD_MASK;
  NvGridLine out = {(uint8_t)NV_GRID_LINE_AUTO, 0, 0u};
  if (tag == 1u) {
    out.kind = (uint8_t)NV_GRID_LINE_LINE;
    out.line = (int16_t)nv_bits_sign_extend(payload, 14u);
  } else if (tag == 2u) {
    out.kind = (uint8_t)NV_GRID_LINE_SPAN;
    out.span = (uint16_t)payload;
  }
  return out;
}

/* Encodes a `GridLine` into 16 bits, saturating out-of-range lines and spans like Rust. */
NV_INLINE uint32_t nv_grid_line_encode(NvGridLine g) {
  if (g.kind == (uint8_t)NV_GRID_LINE_LINE) {
    int32_t v = (int32_t)g.line;
    if (v < NV_GRID_LINE_MIN_LINE) v = NV_GRID_LINE_MIN_LINE;
    if (v > NV_GRID_LINE_MAX_LINE) v = NV_GRID_LINE_MAX_LINE;
    return (1u << NV_GRID_LINE_TAG_SHIFT) | ((uint32_t)v & NV_GRID_LINE_PAYLOAD_MASK);
  }
  if (g.kind == (uint8_t)NV_GRID_LINE_SPAN) {
    uint32_t v = (uint32_t)g.span;
    if (v > NV_GRID_LINE_MAX_SPAN) v = NV_GRID_LINE_MAX_SPAN;
    return (2u << NV_GRID_LINE_TAG_SHIFT) | v;
  }
  return 0u;
}

/* Packed RGBA8888 channel `0 = r, 1 = g, 2 = b, 3 = a` (`r | g<<8 | b<<16 | a<<24`). */
/* Any other channel reads 0 (never a shift by >= 32). */
NV_INLINE uint8_t nv_color_channel(uint32_t rgba, uint32_t channel) {
  if (channel >= 4u) return 0u;
  return (uint8_t)((rgba >> (channel * 8u)) & 0xFFu);
}

/* 1 when `f` is well-formed: known kind/opt, valid bit range, inside a maximal row (32 words). */
NV_INLINE int nv_field_valid(NvFieldSpec f) {
  const int two_word = nv_field_is_two_word(f.kind);
  const uint32_t span = two_word ? 2u : 1u;
  if (f.kind > (uint8_t)NV_FIELD_GRID_LINE || f.opt > (uint8_t)NV_OPT_WIDE_BIT) return 0;
  if (!nv_bits_range_valid(f.shift, f.bits)) return 0;
  if (two_word && (f.shift != 0u || f.bits != 32u || f.opt != (uint8_t)NV_OPT_REQUIRED)) return 0;
  if ((uint32_t)f.word + span > NV_MAX_TABLE_WORDS) return 0;
  if (f.opt == (uint8_t)NV_OPT_WIDE_BIT) {
    if (f.bits != 1u || f.val_word >= NV_MAX_TABLE_WORDS || f.val_word == f.word) return 0;
  } else if (f.val_word != NV_NO_VAL_WORD) {
    return 0;
  }
  if (f.opt == (uint8_t)NV_OPT_BIT0_PRESENT && f.bits < 2u) return 0;
  if (f.opt == (uint8_t)NV_OPT_TAG_XOR && f.kind != (uint8_t)NV_FIELD_LENGTH &&
      f.kind != (uint8_t)NV_FIELD_GRID_LINE) {
    return 0;
  }
  if (f.explicit_bit != NV_NO_EXPLICIT_BIT && f.explicit_bit >= 32u) return 0;
  if (f.inherits > 1u || (f.inherits != 0u && f.explicit_bit == NV_NO_EXPLICIT_BIT)) return 0;
  return 1;
}

/* 1 when `f` is well-formed and all of its words lie inside a row of `words` words. */
NV_INLINE int nv_field_fits(NvFieldSpec f, uint32_t words) {
  const uint32_t span = nv_field_is_two_word(f.kind) ? 2u : 1u;
  return nv_field_valid(f) && words <= NV_MAX_TABLE_WORDS && (uint32_t)f.word + span <= words &&
         (f.opt != (uint8_t)NV_OPT_WIDE_BIT || (uint32_t)f.val_word < words);
}

/* 1 when `f` is explicitly set in `row` (non-inherited fields are always explicit; inherited
 * tables store their explicit bitmask in word 0). */
NV_INLINE int nv_field_explicit(const uint32_t* row, uint32_t words, NvFieldSpec f) {
  if (f.explicit_bit == NV_NO_EXPLICIT_BIT) return 1;
  if (row == NULL || words == 0u || f.explicit_bit >= 32u) return 0;
  return ((row[0] >> f.explicit_bit) & 1u) != 0u ? 1 : 0;
}

/* Per-table `EventSet` listener bitmask word (`0` when `events_word` is `NV_NO_EVENTS_WORD` or OOB). */
NV_INLINE uint32_t nv_row_events(const uint32_t* row, uint32_t words, uint8_t events_word) {
  if (row == NULL || events_word == NV_NO_EVENTS_WORD || (uint32_t)events_word >= words) return 0u;
  return row[events_word];
}

/* Reads a two-word 64-bit unsigned payload (`lo | hi<<32`); 0 if invalid or out of range. */
NV_INLINE uint64_t nv_field_u64(const uint32_t* row, uint32_t words, NvFieldSpec f) {
  if (row == NULL || !nv_field_is_two_word(f.kind) || !nv_field_fits(f, words)) return 0u;
  return (uint64_t)row[f.word] | ((uint64_t)row[f.word + 1u] << 32u);
}

/* Decodes a required or optional scalar field from `row[0..words)`. Returns 1 if present (writing
 * the decoded unsigned/word bits to `*out_bits` when non-NULL) and 0 if absent or invalid. */
NV_INLINE int nv_field_opt_bits(const uint32_t* row, uint32_t words, NvFieldSpec f, uint32_t* out_bits) {
  uint32_t raw = 0u;
  uint32_t val = 0u;
  if (row == NULL || nv_field_is_two_word(f.kind) || !nv_field_fits(f, words)) return 0;
  raw = nv_field_bits(row[f.word], f);
  switch (f.opt) {
    case NV_OPT_REQUIRED: val = raw; break;
    case NV_OPT_ZERO_NICHE:
      if (raw == 0u) return 0;
      val = raw;
      break;
    case NV_OPT_BIT0_PRESENT:
      if ((raw & 1u) == 0u) return 0;
      val = raw >> 1u;
      break;
    case NV_OPT_PLUS_ONE:
      if (raw == 0u) return 0;
      val = raw - 1u;
      break;
    case NV_OPT_TAG_XOR:
      if (f.kind == (uint8_t)NV_FIELD_LENGTH) {
        if ((raw & NV_LENGTH_TAG_MASK) == 0u) return 0;
        val = raw ^ NV_LENGTH_TAG_MASK;
      } else {
        if ((raw & NV_GRID_LINE_TAG_NICHE) == 0u) return 0;
        val = raw ^ NV_GRID_LINE_TAG_NICHE;
      }
      break;
    case NV_OPT_WIDE_BIT:
      if ((raw & 1u) == 0u) return 0;
      val = row[f.val_word];
      break;
    default: return 0;
  }
  if (out_bits != NULL) *out_bits = val;
  return 1;
}

/* Decodes a required or optional signed integer field from `row[0..words)`, sign-extending from
 * its payload width. Returns 1 if present and 0 if absent or invalid. */
NV_INLINE int nv_field_opt_i32(const uint32_t* row, uint32_t words, NvFieldSpec f, int32_t* out_value) {
  uint32_t bits = 0u;
  uint32_t width = f.bits;
  if (!nv_field_opt_bits(row, words, f, &bits)) return 0;
  if (f.opt == (uint8_t)NV_OPT_BIT0_PRESENT) {
    width = (uint32_t)f.bits - 1u;
  } else if (f.opt == (uint8_t)NV_OPT_WIDE_BIT) {
    width = 32u;
  }
  if (out_value != NULL) *out_value = nv_bits_sign_extend(bits, width);
  return 1;
}

/* Encodes a required or optional scalar field value into `f`'s primary bit slice (`*out_word_bits`)
 * and, for `NV_OPT_WIDE_BIT`, its value word (`*out_val_word`). Returns 1 on success, 0 if invalid. */
NV_INLINE int nv_field_opt_encode(NvFieldSpec f, int present, uint32_t value, uint32_t* out_word_bits,
                                    uint32_t* out_val_word) {
  uint32_t wb = 0u;
  uint32_t vw = 0u;
  if (nv_field_is_two_word(f.kind) || !nv_field_valid(f)) return 0;
  switch (f.opt) {
    case NV_OPT_REQUIRED: wb = value; break;
    case NV_OPT_ZERO_NICHE: wb = present ? value : 0u; break;
    case NV_OPT_BIT0_PRESENT: wb = present ? ((value << 1u) | 1u) : 0u; break;
    case NV_OPT_PLUS_ONE: wb = present ? (value + 1u) : 0u; break;
    case NV_OPT_TAG_XOR:
      if (f.kind == (uint8_t)NV_FIELD_LENGTH) {
        const uint32_t norm =
            (value & NV_LENGTH_TAG_MASK) == NV_LENGTH_TAG_MASK ? (uint32_t)NV_LENGTH_EXT_AUTO : value;
        wb = present ? (norm ^ NV_LENGTH_TAG_MASK) : 0u;
      } else {
        const uint32_t norm =
            (value & NV_GRID_LINE_TAG_NICHE) == NV_GRID_LINE_TAG_NICHE ? 0u : (value & 0xFFFFu);
        wb = present ? (norm ^ NV_GRID_LINE_TAG_NICHE) : 0u;
      }
      break;
    case NV_OPT_WIDE_BIT:
      wb = present ? 1u : 0u;
      vw = present ? value : 0u;
      break;
    default: return 0;
  }
  if (out_word_bits != NULL) *out_word_bits = wb;
  if (out_val_word != NULL) *out_val_word = vw;
  return 1;
}

#endif /* NV_HOST_TABLE_WORD_H */
