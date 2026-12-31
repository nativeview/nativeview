# The `core` test suite

These are ordinary `#![no_std]` crates. There is no `mini_core`, no `#![no_core]` and no hand
written lang item: every one of them is compiled against the **real `library/core`**, itself built
by this backend.

```
./scripts/build_sysroot.sh      # ~1 minute, once
./scripts/test.sh               # runs examples/no-core/ and then this suite
./scripts/test.sh 04_iter_range # one test
```

`scripts/build_sysroot.sh` copies `rust-src` into `build/stdlib/`, applies `patches/`, compiles
`core` and `compiler_builtins` with `-Zcodegen-backend`, and installs the two rlibs into
`build/sysroot/`. `scripts/compile_core.sh` then compiles a test with `--sysroot build/sysroot
--crate-type cdylib`, which routes through `CodegenBackend::link` — whole-program dead code
elimination, and a zombie report for anything reachable that the backend cannot express.

Each test has a `.expected` (exact stdout), a `.maxbytes` (a size budget, to catch a lost DCE) and,
for `10_panic` and every `guard_*` test, an `.expect_abort` marker meaning the program must exit
non-zero. Expectations were validated by transplanting each test onto `std` and running it
natively; the only deliberate divergences are the two places where the answer depends on the
pointer width (see `06_num`'s `usize::BITS` and `07_mem`'s `size_of::<&i32>()`, which are 32 and 4
on `wasm32-unknown-unknown` and 64 and 8 on a 64 bit host).

## What is in

| test | covers |
|---|---|
| `01_option` | predicates, `unwrap`/`unwrap_or`/`unwrap_or_else`/`unwrap_or_default`, `map`/`and_then`/`filter`/`or`/`map_or`, `?`, `take`/`replace`/`as_mut`/`flatten`, `PartialEq`, the `Option<&T>` and `Option<bool>` niches |
| `02_result` | `is_ok`/`is_err`, `unwrap_or*`, `map`/`map_err`/`and_then`, `ok`/`err`, `?` through a custom error enum, `Result<T, ()>` |
| `03_cmp` | `Ordering` on every primitive, `reverse`/`then`/`is_lt`, `min`/`max`/`clamp`, derived `PartialOrd`/`Ord` on a struct and an enum, a hand written `Ord`, a generic function over `Ord` |
| `04_iter_range` | `for`, `..=`, `step_by`, `rev`, `sum`/`product`/`count`/`fold`/`max`/`min`/`last`/`nth`, `map`/`filter`/`skip`/`take`/`take_while`/`skip_while`/`filter_map`/`chain`/`zip`/`enumerate`, `any`/`all`/`find`/`position`, `next` by hand, a `u64` range, `Range` as a value |
| `05_slice_index` | array → slice coercion, `len`/`is_empty`, indexing (constant and computed), `get`/`get_mut`/`first`/`last`/`last_mut`, mutation through `&mut [T]`, slice patterns including `rest @ ..`, arrays of structs, 2-D arrays |
| `06_num` | the type constants, `wrapping_*`/`checked_*`/`overflowing_*`/`saturating_*`, `count_ones`/`leading_zeros`/`swap_bytes`/`rotate_left`, `abs`/`signum`/`pow`/`next_power_of_two`, `div_euclid`/`rem_euclid`, the whole cast matrix across the number/`BigInt` boundary, saturating float→int, `NonZero::new` |
| `07_mem` | `size_of`/`align_of`, `replace`/`take`/`swap`/`drop`/`forget`/`ManuallyDrop`, `Drop` order for locals, fields, early returns and moves |
| `08_dyn` | `&dyn`/`&mut dyn`, overridden and default methods, a supertrait, `dyn` in a struct field and in an array, `&mut dyn FnMut` |
| `09_closure` | `Fn`/`FnMut`/`FnOnce`, captures by reference and by value, `impl Fn` returns, `fn` pointers from items and from non-capturing closures, closures through `core`'s combinators |
| `10_panic` | `Option::unwrap` on `None` → `core::panicking::panic` → this crate's `#[panic_handler]`, with the `#[track_caller]` `Location` pointing at the caller, then a non-zero exit |
| `11_fmt` | `write!` against the real `core::fmt`: the format string template, `Display` for the integers, `str` and `char`, width, fill and radix in `Formatter`, explicit argument indices, and `Arguments::as_str` |
| `12_slice_iter` | `iter()`/`iter_mut()`/`for x in &xs`, `rev`/`nth`/`position`/`find`/`enumerate`/`zip`/`map().sum()`/`last`/`min`/`max`/`fold`, `len`/`as_slice` on a partly consumed iterator, `split_at`, subslices, and elements that are structs or zero sized |
| `13_sort` | `sort_unstable`/`sort_unstable_by`/`sort_unstable_by_key` on `[i32]`, `[u64]` and a struct at lengths 0, 1, 2, 16 and 40, plus `swap`, `reverse`, `contains`, `binary_search`, `copy_from_slice`, `starts_with`/`ends_with`, `fill` |
| `14_str` | `len`/`is_empty` on ASCII and non-ASCII, `as_bytes` and indexing it, `bytes()`, `chars()`, `char_indices()`, `==`/`!=`/`<`/`cmp`, `starts_with`/`ends_with`, `contains`, `find(char)` and `find(&str)`, `&s[a..b]` and `get(a..b)`, `trim`, `split(char)`, `from_utf8`, `escape_ascii`/`escape_debug`, `char::len_utf8` |
| `15_ptr` | `null`/`is_null`, `without_provenance` and the `addr` round trip, `ptr::eq` of two raws to one object, `offset`/`add`/`sub`/`offset_from`, `read`/`write`, `read_unaligned`/`write_unaligned`, `byte_add`/`byte_offset`/`byte_sub` over byte and non-byte pointees, `copy` overlapping both ways, `copy_nonoverlapping`, `write_bytes`, `swap`, `&raw` of a struct field, the `*const T` → `*const u8` chain, `from_le_bytes`/`to_le_bytes` at 32 and 64 bits, and `[u8; N]`/`[i32; N]` equality |
| `19_float_fmt` | `Display`/`LowerExp` for `f32`/`f64`: precision, width, fill, sign, the `f64::MAX`/`f64::MIN_POSITIVE` long forms, `NaN`/`inf`/`-0`, `{:?}` on a `char`, and `str::parse::<f64>()` back |
| `20_alloc_box` | `Box` in the four shapes it comes in -- a scalar, a struct written through, a trait object and a boxed slice -- and the drop that runs the pointee's glue and frees the block |
| `21_vec` | `Vec` over the retype: `push` growth and the in-place `realloc`, the zeroed block `vec![0; n]` asks for, the borrow as an ordinary `&[T]`, with both a scalar element and an aggregate one |
| `22_string` | `String`, which is a `Vec<u8>` and nothing else: building one byte by byte and piece by piece, and the decode to `&str` that only happens on a deref |
| `23_format` | `format!`, which is `core::fmt` writing into a heap block that grows under it: width, fill and precision against an allocating sink, plus the host string builder `prelude::JsStr` wraps |
| `24_enum_repr` | `core`'s own enums at every representation: `Ordering` and `mem::Alignment` fieldless with an integer `repr`, `Option<T>`'s niches for a `&T`, a `NonZero` or a `char`, the whole-value writes `take`/`replace`/`insert` make through a `&mut Option<T>`, and `mem::discriminant` |
| `25_array_ref` | `&*p` where the pointee is `[E; N]`, from a plain slot, from the window an `as *mut [E; N]` cast produces and from a slice record -- `itoa::Buffer`'s shape, which is why `serde_json` could parse integers but not print them |
| `26_async` | the coroutine state machine as an enum: the state index as tag, saved locals keyed by `CoroutineSavedLocal` so one survives a suspension, construction and state change. No executor; `block_on` polls by hand |
| `27_dangling` | the pointer a collection holds before it has ever allocated: `NonNull::dangling()` built into a slice, so a `for` over a `Vec` that has never been pushed to runs |
| `28_array_into_iter` | `for x in arr` by value: `array::IntoIter` through `PolymorphicIter`'s unsized tail, so a pointer to a struct with a trailing slice is `{ ptr, meta }`, from both alive ends and with a `Drop` element |
| `29_rc` | `Rc` and `Arc`, both halves. Sized: the strong and weak counts, `get_mut` gated on uniqueness, `ptr_eq` on one block and on two, a `Weak` that does not keep its value alive, the payload glue that runs when the LAST owner goes, `Rc<RefCell<T>>` written through a clone. Unsized: `Rc<[u8]>`, `Rc<[u32]>`, `Rc<[String]>` through the `from_iter` path, an element with a `Drop`, `Arc<[T]>` and an empty tail |
| `30_hashmap` | `nativeview_js_host::collections::{HashMap, HashSet}`: every key class including the BigInt widths and the `str` class, `insert` returning the old value, a struct value written through `get_mut`, `remove`, snapshot iteration, and set dedup |
| `31_vec_string_sort`, `32_vec_string_sort_unstable` | `sort` and `sort_unstable` of a `Vec<String>`: scratch buffers of `MaybeUninit` on the heap and on the stack, holding elements that own memory |
| `33_hybrid_alloc` | `transmute` between a `#[repr(C)]` struct and its bytes, and one raw allocation that holds several types, over `alloc`, `realloc` and `dealloc` |
| `34_debug` | `{:?}` for derived structs and enums, `Option`, `Result`, `Vec`, `String`, `str`, `char` and slices |
| `35_std_hashmap` | all of `std` instead of `#![no_std]`: `HashMap`, `HashSet`, `Mutex`, `OnceLock`, `thread_local!` |
| `36_btree` | `BTreeMap` and `BTreeSet` past one node: splits and merges, `entry`, `range_mut`, `split_off`, `append`, `retain`, set operations |
| `37_vec_native`, `38_string_native`, `39_hashmap_native` | the kernels `patches/` puts under `RawVec`, `String` and `HashMap`, at their edges: raw parts, multi-byte text, colliding and custom hashes |
| `40_phase2g_boundaries`, `41_phase2h_chunks_prefix` | types that must stay out of linear memory although their neighbours are in it: niches of one byte, `catch_unwind`, `as_chunks`, `as_flattened`, casts to a common header |
| `42_usage_witness_fold` | a `static` flag that nothing sets folds to `false` at link time, and what it guards is dropped |
| `43_erased_box` | values of different types behind one `*mut ()` and a destructor |
| `44_swap_places` | `mem::swap` between places of every kind, repeated, with writes in between |
| `45_static_bytes` | static tables and promoted byte slices keep exact bytes and independent storage |
| `46_word_storage_safe` | casts between raw storage and values that the `guard_erased_words` diagnostic must not report |
| `47_shared_dyn` | a boxed trait object moved into an `Rc` or `Arc`: receiver, layout and destructor |
| `ownership/48_dst_places` | a wide pointer that names a JavaScript record, an allocation or a byte address, through casts, projections, moves and layout queries |
| `ownership/49_dst_linear_views` … `55_linear_slices` | [linear memory](../../docs/CONTRACT.md#linear-memory) for every kind of element: slices, unsized tails, `ptr::copy` in and between both models, pointers that reach object model code, values that pass between the two, structs, and the slice algorithms of `core` and `alloc` |
| `ownership/56_unsized_tails`, `57_unsized_chains` | structs that end in a `dyn`, a slice or a `str`, one inside another, with fields named like the keys of the runtime |
| `ownership/58_recasts` | a pointer to one type read as another without any linear memory, raw heap blocks of several types, and slice patterns that borrow |
| `ownership/59_caller_locations` | the line and column `#[track_caller]` reports through every way to make a call, inlined or not, in both models |
| `ownership/60_linear_panic` | a failed bounds check in a function over linear memory reaches the `#[panic_handler]` with its location |
| `ownership/61_linear_arrays` | the storage of an ordinary `Vec` or array that moves to linear memory because of a cast, arrays reinterpreted by value, erased pointers and addresses, long byte literals |
| `ownership/62_matched_once` | what a `match` looks at is evaluated once, however many comparisons its arms come to |
| `ownership/63_first_fields` | a pointer to a struct as one to its first field and back, through `*const ()` and `*const c_void` |
| `ownership/64_str_writes` | every way to write through a `&mut str`: a `Box<str>` in a local, a field or a `Vec`, a leaked one, a `String`, bytes; and that no other string changes |
| `ownership/65_loop_frames` | loops over calls and temporaries that take linear stack, more passes than the stack has room for |
| `ownership/66_erased_reads` | values of every kind behind a `*const ()`, read back through `dyn FnMut(*const ())` |
| `ownership/67_linear_constants` | pointers in constants to and from linear memory: at an offset, into a static, nested, and in functions that only hand them on |
| `ownership/68_object_constants` | the same constants in a program without linear memory |
| `ownership/69_static_rings` | statics that point at each other and into themselves, that are written through each other, and nested `&mut` statics |
| `ownership/70_constant_objects` | trait objects and unions in constants and statics |
| `ownership/71_enum_tags` | enums with a tag of 64 or 128 bits, a negative one, or a niche in the middle, in linear memory and out of it |
| `ownership/72_value_copies` | copies of nested values that are written to afterwards, in functions compiled when the program is linked |
| `ownership/73_linear_numbers` | every operator and cast of every number type at its edges, and `fma`, `scalbn` and `ilogb` on random numbers, in the same functions |
| `ownership/74_intrinsics` | every intrinsic that reaches the backend, from a function of either kind |
| `ownership/75_erased_pointers` | pointers that are masked, moved by bytes, rebuilt with a length or turned into a word after they lost their type |
| `ownership/76_struct_casts` | pointers to a struct that are cast to one with other names or types of fields, which stay out of linear memory |
| `ownership/77_struct_casts_in_memory` | the same casts of structs that are in linear memory |
| `ownership/78_struct_moves` | values that are moved through such a pointer, and vectors and boxes that are taken over by one |
| `ownership/79_struct_moves_in_memory` | the same moves in linear memory |
| `ownership/80_struct_pointers` | structs with other names of fields that a cast reaches through a pointer |
| `ownership/81_unwritten_constants` | constants without a value in some of their bytes, and the buffer of `slice::sort`, which is one |
| `ownership/82_first_bytes` | structs that start with a byte, by a pointer to that, and the offset of a part of a string by its address |
| `ownership/83_opaque_pointers` | boxes of structs with one field, and of counted ones, through `*mut c_void` and back |
| `ownership/84_array_values` | arrays that are cloned, copied, swapped and replaced where one is a part of a longer one |
| `ownership/85_nested_arrays` | boxes of arrays of arrays that are dropped, however deep they are |
| `ownership/86_struct_references` | references to a struct that are transmuted to ones with other names of fields, which stay out of linear memory |
| `ownership/87_struct_reference_layouts` | slices, options and structs of such references |
| `ownership/88_struct_walks` | structs of numbers that are indexed, sliced and walked through from the first field |
| `ownership/89_struct_bytes` | the bytes of structs of numbers, structs of a single number, and casts of null and dangling pointers |
| `ownership/90_partial_structs` | structs that are written one field at a time in memory that nothing was written to |
| `ownership/91_typed_memory` | memory from `alloc` that is written as one type and read as bytes |
| `ownership/92_kept_locals` | locals that are assigned while a raw pointer to them is around |
| `ownership/93_addresses` | functions as numbers and back, and the addresses of strings and their parts |
| `ownership/94_linked_functions` | what the fixtures before it are about, in functions compiled when the program is linked |
| `ownership/95_struct_runs` | structs in a row as what they consist of, and fields of different types |
| `ownership/96_array_rows` | structs and arrays as arrays of rows |
| `ownership/97_linear_arrays` | structs of numbers as arrays that are in linear memory |
| `ownership/98_vec_parts` | vectors and boxes that are put together from the parts of one with other elements |
| `ownership/99_counted_arrays` | `Rc` and `Arc` slices of arrays, out of a `Vec`, an iterator and a box |
| `ownership/100_address_ranges` | how long an exposed address lasts, and how far it leads: every byte of what `__rt.expose` named, and more of them than a table of pointers would hold |
| `ownership/101_struct_addresses` | an exposed address of a `#[repr(C)]` struct, a `Box` or a `Vec` of them, plus a byte offset, recovered as a field, the next element, or the struct again, including a write |
| `ownership/102_zst_pointers` | a pointer, a slice, a subslice, a struct field, or a range of a zero sized place: a dangling alignment, not null, `start == end`, and `ptr::eq` round-trip |
| `ownership/103_address_edge_cases` | fresh heap blocks exposed before retype, single-field and single-element aggregates, non-zero sub-arrays, straddling structs, layout-compatible aggregate recasts, interior field pointers, non-zero array windows, recast kind checks, and stack array identity |
| `ownership/104_address_pass7` | opaque and niche enum leaves, fresh/retyped heap edge cases (`write_bytes`, `i8`/`bool`/`S`, `realloc`, `Box::new_uninit`, stack `MaybeUninit`), out-of-order field offsets and `container_of`, nested/array/`Vec` interior pointers, overlapping `aggregateView` copy, `ptr::eq`/`offset_from`/sub-array identity, window-over-recast, hybrid `ByteSet` recovery, heterogeneous tuples, `FakeRc` ZST fields, and linear ZST stride |
| `ownership/105_address_pass8` | unified `is_rc_inner` for `Arc<Zst>`/`Rc<Zst>` and user `FakeRcCell`, ref-derived interior struct expose, tuple `container_of` after `ptr_cmp`, multi-level nested struct/tuple `container_of`, `offset_from`/`byte_offset_from` on struct and reordered tuple fields, `ptr::eq` on `aggregateView`/sub-array interior fields, hybrid `lin_from_addr` on embedded array `subBufs`, `HasPtr2 as *const u8` + `realloc`, and `aggregateView` cache key invalidation |
| `ownership/106_address_pass9` | pre/post-`_retype` held `aggregateView` `ptr::eq`/ordering, `fieldPlace` over boxed pinned elements and `range.others` keyed views, coherent `lin_from_addr` root+`subBuf` and scalar/opaque-enum `range.others` promotion, `buildNode` relative child offsets in nested structs and sub-arrays, and `realloc` inheriting `block.kind`/`block.es` onto opaque `ByteSlot` |
| `ownership/107_address_pass10` | unconditional `realloc` `ByteSlot` on retyped blocks, `erase` preserving `fo`/`fs`/`fl`, `fieldPlace` walking embedded arrays and `ptr_eq` on `_boxed` stand-ins, stable synthetic addresses and nested container write-through after `promoteToLinear`, `Big66Struct` child-before-parent promotion and shared `range` opaque enum holes, and 1-element padded struct array stride |
| `ownership/108_address_pass11` | `mem::swap` on promoted bound containers without clobbering or aliasing, `linAliases` lifecycle on `lin_dealloc`/`lin_realloc` and `Box::new` drop linear free, no root re-promotion on padding/opaque holes, `Big66SubEnum`/`Big66ArrEnum`/`Big66WithMid` guarded promotion, `as_ptr_range` one-past-the-end and ByteSet `as usize` canonicalization, exact 1-element `[Packed; 1]`/`[Align16; 1]` strides, `ptr::eq` on promoted aliases/views, 1-byte non-`u8` and `Box::into_raw` `realloc`, unindexed 1D/2D embedded array `ptr::eq`, and `Vec<S>` push/`vec_realloc` after `promoteToLinear` |
| `ownership/109_address_pass12` | two-phase `dropLinAliases` with interleaved ranges, `__rt._own` detachment on unboxed `Box<NonCopyS>` and partial non-`Copy` field moves, leading+trailing `lin_alloc_guarded` gaps and exact `lin_realloc(8->9)`, promoted `Box`/`alloc` aggregate `realloc` and `ptr::copy`, `Box<i8/bool>` recast proxy `realloc`, `to_linear` alias sync, lazy materialization on linear-written spare `Vec<S>` slots, sub-range `offset_from`/`ptr::eq`/`ptr_cmp`, enum variant switch after payload promotion, `_has_bound_descendant` swaps (`Option<S>`, `Big66WithS`), `alloc_zeroed` `OneByteBool`, and leak-free `freePromotedRange` |
| `ownership/110_address_pass13` | enum variant switch (`overwrite`, direct assign, round-trip, `Option<S>`) pruning and freeing stale `range.others`, `Vec<[u32; 2]>` spare-slot array materialization, direct `to_linear` embedded-array `mem::swap`, ByteSet pointer `offset_from`/`ptr::eq`/relational canonicalization, `linear_views` Proxy `bool`/unaligned ops, multi-element `OneByteBool` `wrap` + `u8` backing, coherent `to_linear` on exposed sub-arrays/fields, `*const u8` `ByteSlot` span, ref-promoted whole-local `Move` detachment, and `Vec`/`Box` growth freeing `range.others` |
| `ownership/111_address_pass14` | multi-byte `rt.wrap` element strides/bytes and 1-byte `i8`/`bool` scale recasts, `rt._own` detaching exposed `_addrs` arrays, `toLinear`-before-`expose` on `Box<S2>` fields and `Box<Wrap2>`/`Box<Big66WithArr>` sub-arrays with zero split-brain/leaks, raw-pointer deref field pinning `(*raw_ptr).e`, `Vec<[u32; 0]>` zero-width `chunk_slice`, erased embedded-array element `ptr::eq`, nested/struct `overwrite` pruning of `range.others`, `_boxes`-only `isOtherLive`, `detachRealloc` `_boxes` re-attach, and `shallow_copy` detaching exposed pinned children |
| `ownership/112_address_pass15` | `Box<u32>`→`rt.wrap`→`realloc` resolved via `_place`, `OneByteU8`→`*const i8`/`bool`/`*mut i8`, `rt.wrap` over `ByteSlot` step-1 and field/tuple `rt.wrap` identity + nested writes, `strip_unused_pin_leaves` retaining `fl` under `expose`+`to_linear`, `rt.made`/`_pin_slot`/`_pin` preserving parent `fs`/`fl`, unified enclosing-root pre-expose `to_linear` (`Box<OuterArrS>`, `Vec<[i32; 4]>`, `Box<[i32; 4]>`, `Box<Big66WithArr>`), `(*p_arr)[1].y` `array_ref` pinning, `Box<Outer0Arr>` `ptr::eq`, and zero-width `chunk_slice` origin stride + `ptr::eq` |
| `ownership/113_address_pass16` | unified `_valid_box` validation + `_retire`/`swap` `_boxes` refresh on unboxed `*Box::new(T)`/`*Box::new([T; 2])`/`mem::swap`, lifted array-leaf `walkEnclosingRoot` and `promoteInnerBest` (`Box<[S; 2]>`, `Vec<[S; 2]>`, `Box<[[i32; 4]; 2]>`, `Box<Big66WithInner>`), `strip_unused_pin_leaves` retaining `fl` under `to_linear` without `expose`, `makeWrapped` nested child `_boxes`, `slotOf`/`toLinear` preserving `fo`/`fs`/`fl`, zero-width `chunk_slice` origin `kind`/`leaves` + `es`-scaled `unwrapOrigin`, `ptr_eq` across `_struct_views`/linear/bare `_boxes`/distinct dangling buffers, scalar-to-wrapper `unscale`, and erased promoted `Box<S>` `realloc` |
| `ownership/114_address_pass17` | `_retire` skipping promoted Proxy traps and lazy spare-slot getters (`Vec<&str>`, `Vec<WithStr>`), unified `_unwrap_struct_view` in both `toLinear` and `rt.expose`, exported `aggregateView` scalar-to-aggregate `unscale` (`TwoU16`, `F32Wrap`, `FourU8`, `[u32; 2]`→`S`), zero-width `chunk_slice` `expose` on `ByteSlot`/`Box<[S; 2]>`/`Box<[u32; 4]>` and `[S; 0]`→`*const S` `thin`/`tail_rec`/`shiftOrigin`, `strip_unused_pin_leaves` retaining `fl` under `ptr_eq`, `es`-scaled dangling pointer `ptr_eq`, and `onEnumSwitch` using `_valid_box` |
| `ownership/115_address_pass18` | `_unwrap_struct_view` aggregate promotion (`restruct`/`aggregateView` over `[S; 2]`), `_struct_views` array-element offsets (`ArrWrap.arr[1].y`, `FourU8.b[2]`), `rt.expose` preserving `delta`/`of` (`TwoU16.b` over struct field, `restruct`, stacked `wrap(aggregateView)`), zero-width `chunk_slice` `recast`/`shiftOrigin`/`thin`/nested `_origin`/`ByteSlot` field expose, byte-granular dangling `offset`/`ptr_eq`/`ptr_cmp`/32-bit wrap, `#[repr(transparent)]` wrapped `[T; N]` `pin_field` `aes`, `detachRealloc`/`vec_realloc` skipping lazy spare-slot getters, and `isOtherLive` using `_valid_box` |
| `ownership/116_address_pass19` | lazy byte-snapshot spare-slot preservation across `vec_realloc`/`detachRealloc` (`Vec<S>`, `alloc`+`realloc`, `Vec<WithStr>`), stacked/direct/nested `restruct` views (`leaves`/`composeFields`/`show` child `_boxes`/`_pin` unwrap), `restruct` refs without `fl`, `promoteAggregate` on unpinned `Box<HolderS>.inner`, typed `unscale` `leavesCompatible` (`SRev`, `SF32`, `OuterZ`, uninit `Vec<S>`), `rt.window` field string keys and zero-width aggregate `es`, dangling `slotOf`/`chunk_slice`/`offset_from`, `rt.thin` scalar-to-aggregate `leaves`, `MaybeUninit<[S; 2]>::assume_init_ref()` `array_ref` stride, and `rt.wrap` over offset struct-field `ByteSlot` |
| `ownership/117_address_pass20` | `rt._put` skipping lazy spare-slot getters (`Vec<WithStr>::push` before/after `reserve`), `realloc` on promoted unwindowed `Box<[S; 2]>`, nested `restruct` `directSlot` (`of.key !== undefined` and 2-level), `lin_addr`/`scale` unwrapping `_struct_views` (`-Copt-level=3` `container_of`), `composeFields` sub-map retention (`> 64` leaves), `leavesCompatible` opaque tail overlap + `container_of` (`size > of.size`), `rt.thin` `[S; 0]` typed compatibility & linear origin, `rt.wrap` `wrap-field` cache key & unaligned phase, struct-field `window(h.x, 1)` offset round-trip & `expose`, `isOtherLive` index refresh across `slice::swap`, dangling `window`/`slice`/`subslice`, past-the-end `tail_rec` stride, and `_element_view` `fo` preservation |
| `ownership/118_address_pass21` | nested `> 64`-leaf `restruct` `directSlot` UAF fix & no inner `fl` leak, stacked `> 64`-leaf `show()` `fo`, lazy-safe `tail_rec`/`realloc`/`made` on promoted `Vec<WithStr>` garbage spare slots, aligned byte `copy_nonoverlapping` isolation, `rt.thin` on numeric/linear `U8` pointers, field `ByteSlot` non-zero `of.at` & `container_of` `fo > 0`, promoted+erased `Box<[[S; 2]; 2]>` `realloc`, flattened `restruct` hop offsets, `linAddr` `fo` over `_struct_views`, `leavesCompatible` plain fields behind non-plain fields (`SrcMid -> DstMid`), plain `> 64`-leaf array/`Vec` swap/replace, deterministic stack-local linear reclamation, `[[u32; 4]; 2]` past-the-end stride, `without_provenance` slice, `window` over offset field `ByteSlot`, `_view_home` `ptr::eq`/`container_of`, and unpromoted `Box<[S; 2]>` `realloc` retirement |
| `ownership/119_address_pass22` | heap-owned `Box::into_raw` surviving GC finalizers, `> 64`-leaf direct inner struct overwrite syncing linear without UAF, stacked `> 64`-leaf flattened `restruct` 1:1 `segOffs` (same-type & scalar recast), `rt.thin` on unexposed bare stack struct via `rt.erase` layout, offset & width `> 1` struct-field `window`, `liftFieldOf` array `container_of` (`[Container; 2]`), lazy spare `copy_nonoverlapping` promoted→unpromoted, per-element lazy `buildLazySnapObj` (`Vec<[&str; 2]>` / `WrapStrArr`), non-`&str` pointer fields in `aggregateView`, all 5 deterministic `_free_locals` leak paths (loop, by-val param, pure Object-model caller, stack `unscale`, `ownedLin`), `pruneStaleOthers` non-field/`ByteSlot` swap preservation, and promoted `Vec<MixedEnum>` raw byte/word access |
| `ownership/120_non_byteset_pointers` | dedicated pure non-ByteSet fixture (`rt.U8 === undefined`, `__rt.to_linear = 0`): pre-`lin_init()` `without_provenance` through `thin`/`unscale`/`slice`, `strip_unused_pin_leaves` retaining `fl` for offset field `recast`/`wrap`/`window` and 2-level nested `container_of`, `[Container; 2]` `container_of`, offset & width `> 1` struct-field windows, `_view_home` `ptr::eq`/`container_of`, and `[[u32; 4]; 2]` past-the-end stride |
| `guard_as_chunks` | `as_chunks` over a flat buffer, which used to abort: the chunks are views of it |
| `guard_erased_words`, `guard_erased_words_ext` | a JavaScript value put into raw words or bytes is reported at the application's cast, also when the cast itself is in `core` |
| `guard_map_key` | a gap that is a **type** error: an aggregate cannot be a host `Map` key, and the sealed `MapKey` trait says so at the call site |
| `guard_rc_str` | `Rc<str>`, which used to be reported as unsupported: a `str` tail is a run of bytes like a `[u8]` one |
| `guard_use_after_free` | a cast through a pointer into a block that has been freed: `dealloc` poisons the block and remembers it, and the next cast says so |
| `guard_zeroed_retype` | a zeroed block retyped to something whose zero has no spelling here: a fat pointer, because there is no buffer for an all-zero `&[T]` to name |

`30_hashmap` and `guard_map_key` are the only tests that link a crate beyond `core` and `alloc`.
`scripts/test.sh` builds `nativeview-js-host` through the backend into an rlib and offers it to every test
with `--extern`; a test that never names it links nothing. `35_std_hashmap` uses the one in `std`.

`12_slice_iter`, `14_str` and `15_ptr` are the stage 1.5 suite. Before the `{buf, off}` pointer
model all three were impossible: `[T]::iter` is a pair of raw pointers walked with `add` and
subtracted with `offset_from`, `str` is a byte buffer as soon as `core` touches it, and
`core::ptr` is the thing itself. A pointer is now a **slot** — a JavaScript container plus a key
into it, with the offset counted in elements — so a dereference is an assignable place, an offset
is a new record, and all of it has an exact JavaScript form. `CONTRACT.md` has the model;
`15_ptr` is its unit test.

The regression that section exists for is `s.as_bytes().len()`. It used to return `undefined`: a
`*const u8` taken from a string was the string itself, and the slice built from it had no length.
It was the only silent miscompile the spike ever had, and `14_str` pins it.

## What is out, and why

Everything below has one cause or the other. They are not arbitrary gaps; each is a consequence of
a documented decision or of a specific unfinished piece, and each has a specific thing that would
remove it.

### 1. Reading an object as bytes

Scalars are read as each other wherever they are: as chunks, as wider or narrower integers, through
`align_to` or a pointer cast (`ownership/58_recasts`). A **struct or enum that is a JavaScript object**
has no bytes, so a cast to another type of a place that holds one asks for something that is not there.
Whether it does is only known when the program runs, and `__rt.unscale` or `__rt.chunk_slice` throws
(`CONTRACT.md`, "Casts"). A type whose bytes the program looks at in a way the compiler can see
lives in linear memory instead, and then every read is an ordinary one.

### 2. Formatting, past the part `11_fmt` covers

`write!` works, and so do the `Display` impls behind it — including the **floats**, which `19_float_fmt`
covers end to end against a native transplant: the full `Display`/`LowerExp` surface, `f64::MAX` and
`f64::MIN_POSITIVE` printed without an exponent, the non-finite spellings, and `str::parse::<f64>()`
back the other way.

So does `Debug`, derived or not, and with it `Result::unwrap` and `Result::expect`, whose `E: Debug`
bound coerces to a `&dyn Debug`: `34_debug` covers `{:?}` and `{:#?}`. That coercion makes every `Debug`
impl it can reach part of the program, so `.ok().unwrap()` is still the smaller spelling where the
message does not matter.

`{:?}` on a `char` escapes through a buffer of `AsciiChar` and calls `as_str` on it. `AsciiChar` is a
fieldless one-byte enum, and a slice of any one-byte element decodes to the string its bytes spell
(`CONTRACT.md`, "`str` is a hybrid"); `examples/no-core/16_byte_enum_str.rs` pins that cast at mini_core
scale, where it is one line rather than a dozen frames down inside `core`.

`&s[a..b]`, `contains` and `find` with a `&str` pattern need that cast as well, because slicing can
panic and the panic names the offending `char` (`str::slice_error_fail`); `14_str` exercises them.

`patches/0001-panic-without-formatting.patch` is still applied, and still does exactly what it did:
the runtime arm of `core`'s `const_panic!`, `panic_bounds_check`, `panic_display` and
`assert_failed` panic with a fixed string rather than a formatted one, so bounds-checked indexing,
`clamp`, `Option::expect`, `assert!` and `unreachable!` all work with a less specific message.

### 3. Everything else

* `write_bytes` of anything but zeros over a struct that is a JavaScript object.
* `f16` / `f128`: JavaScript has neither.
* SIMD: every `simd_*` intrinsic is a zombie.
* atomics with real concurrency: the atomic intrinsics lower to plain single-threaded operations.
* `PanicInfo::message()`: it is a `fmt::Arguments`, and the handler in `prelude.rs` reads
  `location()` instead, which is a plain struct.

## How a gap reports itself

Nothing here fails silently. An expression the backend cannot lower becomes a *zombie*: the item is
still emitted, with a `__rt.js_abort(...)` in place of that expression, and the link step reports it
only if the whole-program walk finds it reachable — with the chain that made it reachable:

```
error: core/src/ascii/ascii_char.rs:1186:23: rustc_codegen_js cannot cast a pointer to
       `[ascii::ascii_char::AsciiChar]` into a pointer to `str`
  = note: in `<escape::EscapeIterInner<N, escape::MaybeEscaped> as fmt::Display>::fmt`
  = note: required by `<char as fmt::Debug>::fmt`
  = note: required by `str::slice_error_fail_rt`
  = note: required by `str::slice_error_fail`
  = note: required by `<core::str::pattern::StrSearcher<'a, 'b> as core::str::pattern::Searcher<'a>>::next`
  = note: required by `<&'b str as core::str::pattern::Pattern>::is_contained_in`
  = note: required by `core::str::<impl str>::contains`
  = note: required by `rust_entry`
```

That was `"hello".contains("ell")`, in full, before the cast in its first line had an answer: a
substring search slices, slicing can panic, the panic formats a `char`, and formatting a `char`
reinterprets a buffer of `AsciiChar` as a `str`.

That chain is the reason the boundaries above are stated as precisely as they are: each one was read
straight off a report like this.

The second shape is the run time guard. A few questions cannot be answered when an item is lowered
because the type does not carry the answer — whether a buffer holds the elements a cast asks for,
whether a byte count is a whole number of them — so the check moves into `__rt` and throws. Those
are listed in `CONTRACT.md` under "Still not supported", and `guard_zeroed_retype` and
`guard_use_after_free` are tests that keep two of them loud.
