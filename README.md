# BioWare formats workspace

Rust libraries for reading and writing game resources from the Infinity,
Aurora, Odyssey, and Eclipse engines. Each engine has its own crate in this
Cargo workspace. Odyssey uses Aurora codecs for wire layouts they share.
Infinity and Eclipse have their own codecs for the layouts listed below.

Use `odyssey-formats` for Knights of the Old Republic I and II. The
`kotor-formats` compatibility crate exposes the same resource types under
the original Rust import paths and also provides the patcher INI API.

## Crates

| Crate | What it holds | Dependencies |
| --- | --- | --- |
| [`kotor-ncs-isa`](crates/kotor-ncs-isa) | The NCS bytecode instruction set, as data | none |
| [`kotor-ncs`](crates/kotor-ncs) | NCS reader/writer and DeNCS-algorithm decompiler | `kotor-ncs-isa` |
| [`aurora-formats`](crates/aurora-formats) | GFF V3.2, TLK V3.0, LTR V1.0, TXI, BMU, ERF V1.0, and KEY/BIFF V1, including Neverwinter Nights: Enhanced Edition KEY/BIFF authoring | none |
| [`odyssey-formats`](crates/odyssey-formats) | KotOR I and II resource codecs, including RIM, 2DA, SSF, LIP, LYT, VIS, TPC, area WOK, and Odyssey audio containers. Reuses the shared Aurora codecs. | `aurora-formats` |
| [`kotor-formats`](crates/kotor-formats) | Compatibility re-exports and the patcher INI API | `odyssey-formats` |
| [`kotor-diff`](crates/kotor-diff) | Compares two files and says what changed | `kotor-formats` |
| [`infinity-formats`](crates/infinity-formats) | Infinity Engine KEY and uncompressed BIFF V1, TLK V1, and plaintext 2DA V1.0 | none |
| [`eclipse-formats`](crates/eclipse-formats) | Uncompressed Dragon Age: Origins PC ERF V2.0 and GFF V4.0 template inspection and inline scalar editing | none |

They are split so a consumer takes only what it needs. A script compiler can
take the instruction set alone, or `kotor-ncs` when it also needs to read
bytecode and decompile it. A patcher takes the structured formats and not the
bytecode. Neither side has to depend on the other.

Use `odyssey-formats` for KotOR I and II game resources. Use
`aurora-formats` for shared GFF, TLK, and LTR layouts. The existing
`kotor-formats` resource paths expose the same types, so callers can migrate
one dependency at a time when they resolve the same repository ref.
The patcher INI API is still available at `kotor_formats::ini`.
A project can depend on both public crate names while it migrates. A GFF,
TLK, LTR, 2DA, SSF, or archive value can pass between the old and new paths
directly when Cargo resolves both from the same Git source and ref. Keep
the legacy crate in consumers that still use its INI editor.

Infinity and Eclipse each keep their own versioned layouts. The Infinity
TLK V1 writer packs string data while retaining each entry’s text bytes.
Use `infinity_formats::key` to select a BIF and `infinity_formats::biff` to
resolve its resource locator. The BIFF reader handles ordinary files and
fixed tilesets. It exposes the tile payload, tile count, and byte stride stored in the BIFF,
so a standalone TIS header can be assembled separately if needed.
Eclipse GFF V4.0 exposes struct templates and edits existing inline scalars
on PC, Xbox 360, and PS3. Use `StructStep::Field` or
`StructStep::ListElement` with `scalar_at` and `set_scalar_at` to reach fields
inside typed structs or homogeneous struct lists. A referenced struct is
edited in place, so other references to it see the new value. Root scalar
methods keep their existing behavior. Edits retain all other bytes.
The ERF V2.0 codec retains UTF-16 names, resource order, and payloads while
packing the ERF V2.0 directory and resources. Their writers preserve logical
content and metadata. Original gaps, offsets, and padding may change.


`odyssey_formats::keybif::encode` creates deterministic KEY V1 / BIFF V1 files
from borrowed `BifArchive` and `BifResource` inputs, including empty archives
and payloads. It preserves archive/resource order, lowercases ASCII resrefs,
and rejects unsafe paths, duplicate identities and format overflows. The
binary 2DA writer also supports tables with zero rows, writing an empty data
pool after the column labels and row count.

`odyssey_formats::mdl` writes PC Odyssey MDL/MDX tile models from indexed
textured geometry, with a separate UV layer for optional lightmaps.
`encode_static_tile` accepts named trimeshes directly below a dummy root.
Each mesh keeps its own material and index array, and its vertices use the
root's coordinate space. Use `encode_static_tile_with_aabb` when a static tile
also needs a collision mesh. Supply a surface ID for each face and an explicit
tree whose first entry is the root. Each face must appear in exactly one leaf.
This writes the model's AABB node. Area walkmesh files use the separate
`odyssey_formats::walkmesh` API.

Use `encode_static_tile_with_lights` for a static tile with lights directly
under its root. A light can supply position, optional static color and
intensity controllers, and flare textures with their sizes, positions, and
color shifts. Render meshes, an optional AABB mesh, and lights are written in
that order. A light-only model has an empty MDX.

Use `encode_static_tile_with_emitters` to add root-relative particle emitters.
Supply time-zero controller rows and the native flags. The emitter's depth
texture name and depth-texture flag are separate fields. An emitter-only tile
has an empty MDX, and the reserved header byte can be carried through when
rebuilding existing data.

Use `encode_animated_mesh` to add named clips and
timed events to a single mesh. Clips can key
position, XYZW rotation, and scale on the root and its mesh child.

If you rebuild an existing PC model, `ModelBytes::with_source_controller_metadata`
can copy the original controller records' metadata from its MDL. The source
and rebuild need the same edition, ordered node trees and clips, and identical
controller shapes and data. The method retains those metadata bytes even when
node IDs or physical offsets have changed. A normal rebuild writes canonical
controller records. The original layout still requires a native in-place edit.

For standalone PC models with matching named node paths and types, use
`ModelBytes::with_source_node_numbering` to retain source node IDs and sibling
order in the geometry and animation trees. Node records stay at their rebuilt
offsets. It writes
names in ID order both in the offset table and in the string data so older
readers can also resolve the original names. Supermodel IDs use inheritance
and require the separate `with_supermodel` path.

Use `ModelBytes::apply_controller_data_from` when controller edits need the
original native layout. Call it on the original pair and pass a rebuilt MDL
with the edited controller data. It writes the referenced keys at their existing
source offsets and checks the node hierarchy, controller shapes, and static
poses before any write. It is intended for edits such as emitter parameters
or animation keys that retain the original channel and keyframe counts.

`odyssey_formats::pth::PathGraph` reads and writes ordered navigation points and
directed edges for both KotOR editions. The writer creates contiguous connection
ranges. Use the generic GFF API to retain fields outside the path graph.

`odyssey_formats::lip::LipFile` reads and writes standalone Odyssey LIP V1.0
resources. It preserves finite duration and timestamp values, keyframe order,
and every shape byte. The parser rejects trailing bytes after the declared
keyframes. `validate_timeline` checks playback timing bounds and keyframe order.

`kotor-diff` answers one question from two ends. A query tool compares resources
structurally and can patch and merge them; an instruction-file editor needs the
same comparison to work out what a mod did, so it can write the instructions
that reproduce it. Two tools had each grown their own copy. Its JSON layer sits
behind a feature, so a consumer that only wants the file comparison does not
pull in serde.

## Taking more than one crate

Cargo resolves a git source once, so every dependency taken from one repository
has to name the same ref. A consumer cannot pin each crate separately.

So pin one tag and take every crate from it. A tag is a point in the whole
repository, so whichever you name carries the crates as they stood at that
release. `vX.Y.Z` is the one to prefer; the per-crate tags name the same commits
and exist so each changelog has somewhere to point.

```toml
odyssey-formats = { git = "https://github.com/kolto-labs/bioware-formats", tag = "v0.4.0" }
kotor-diff = { git = "https://github.com/kolto-labs/bioware-formats", tag = "v0.4.0" }
```

The crates keep their own version numbers, which do not have to match — what
matters is the ref, and a release publishes every crate at the same one.

Nothing here is on crates.io, so the crates do not name each other by version —
only by path. A version requirement would be one more thing to keep in step with
every release, and when it fell behind it broke the published tag rather than
anything a test would catch.

The BioWare formats workspace and the compatibility crate are MIT licensed. A Git tag
provides the pinned source for Cargo consumers. Registry publication is a
separate release step.

## Odyssey textures

`odyssey_formats::tpc` reads and writes single-layer TPC textures for KotOR I
and II. It carries grayscale, RGB, RGBA, BC1 and BC3 mip data and preserves
embedded TXI text. Callers provide the encoded pixels for each level.
`Texture::decode_mip` decodes BC1 and BC3 levels to RGBA pixels. The API also
works through `kotor_formats::tpc`.

Use `Cubemap::parse` and `Cubemap::to_bytes` for native BC1 or BC3 cubemaps.
Each of the six faces has its own mip chain. Face indices follow the order
stored in the TPC. `decode_face_mip(face, level)` decodes one face level to
RGBA in its stored orientation. If you are displaying the faces in an
engine or exporting them to another format, apply that format's face
orientation at that boundary. The TPC writer keeps the native order, alpha
test, reserved header bytes and embedded TXI.

Use `Flipbook::parse` and `Flipbook::to_bytes` for compressed BC1 and BC3
animations with a `proceduretype cycle` TXI. `grid()` reads the frame columns,
rows and playback rate. The file stores a complete mip chain for each
frame even though the header mip count is one. `decode_frame_mip` decodes
one stored frame and mip without rearranging its rows. The writer preserves
native frame order, the alpha test, reserved bytes and the original TXI. Some retail KotOR II
textures use `fp` where the cycle TXI expects `fps`. Read those with
`Flipbook::parse_compatible` to recover the frame rate while keeping the
original spelling. `grid().uses_legacy_rate` identifies that recovery.

For authored pixels, `aurora_formats::block_compression::BlockCompression`
encodes and decodes row-major RGBA at a single level. Supply the encoded
levels to the TPC or DDS writer. BC1 encodes binary alpha using a threshold
of 128. BC3 fits an interpolated alpha palette. Both encoders are lossy and
repeat the last texel into partial blocks along the image edges.

Use `odyssey_formats::dds` to interchange single-layer BC1 or BC3 levels with
tools that read legacy DXT1 or DXT5 DDS. It copies the compressed blocks in
mip order. TXI and the TPC alpha-test value stay with the source texture.
The DDS reader also accepts the DX10 header for one 2D BC1 or BC3
surface. Use `dds::encode_dx10` to write that header with its sRGB and
alpha-mode metadata. A parsed DX10 surface writes back with that metadata
and the same mip blocks. The ordinary `dds::encode` API writes legacy DDS.

The [Microsoft DDS interchange layout](https://learn.microsoft.com/en-us/windows/win32/direct3ddds/dds-header)
has a four-byte signature and a 124-byte header. Use
`aurora_formats::bioware_dds` for the compact 20-byte native resource. The
native codec retains the alpha word, stored mip levels and any opaque bytes
after a full mip chain. Odyssey and the compatibility crate re-export it.

## Audio containers

`odyssey_formats::audio::Audio` identifies plain WAVE and MP3, KotOR
streamsounds WAVE, compact voice WAVE, and the legacy RIFF prefix on MP3.
It lets callers extract the original media and replace it with media of the
same container kind while keeping the game-specific prefix byte for byte.
Use `aurora_formats::audio` to read or write the Aurora BMU V1.0 header.
Sample decoding and encoding belong to the media codec used by the caller.

## Design

### Round-trip serialization

| Format | Source-preserving output | Rebuilt output |
| --- | --- | --- |
| Aurora and Odyssey GFF V3.2 | `GffDocument::to_bytes_with(GffWriteMode::Preserve)` keeps section offsets, field order, repeated labels, padding and trailing bytes. It supports same-type, same-width edits and rejects writes that conflict at a shared offset. | `GffDocument::to_bytes` rebuilds section tables and allows structural edits. `GffFile::to_bytes` continues to rebuild the tree. The legacy parser keeps the first occurrence of repeated labels. |
| Infinity plaintext 2DA V1.0 | `TwoDaDocument::to_bytes_preserving_layout` retains spacing, line endings, comment lines and surplus cells. It accepts variable-length cell edits and fills missing cells with the default token as needed. | `TwoDa::to_bytes` and `TwoDaDocument::to_bytes` emit normalized whitespace and line endings and omit comments. |
| Odyssey LYT | `LytDocument::to_bytes_preserving_source` replaces only edited XYZ coordinate tokens. It keeps original section order, labels, spacing, line endings, comments and trailing text. | `LytDocument::to_bytes` and `LytFile::to_bytes` write canonical ASCII. Use `LytFile` for section or topology changes. |
| Infinity BIFF V1 | `BiffFile::replace_resource` replaces a same-size payload in place and preserves the directory and all other bytes. | No archive repacker. |
| Eclipse GFF V4.0 | The inline scalar editor changes only the selected value's bytes, including in typed structs and struct lists. | No general tree writer yet. |
| Eclipse ERF V2.0 | Resource names, order and payloads are retained. | The writer repacks the directory and payloads, so offsets and padding can change. |

The GFF source-backed reader checks that references stay within their declared
sections. It is also available as `odyssey_formats::gff::GffDocument` and
through the `kotor-formats` compatibility crate. Rebuilding is the default for both document writers. Choose source preservation
explicitly when layout and untouched bytes matter.

**LYT and VIS preserve scene data with canonical ASCII output.** LYT stores rooms, tracks, obstacles, and door hooks in file order. Door hooks retain the reserved column, XYZ position, and four orientation components in file order. VIS stores outgoing visibility per observer, including zero-count records, and writes lowercase room names in lexical order. Both `parse` methods enforce declared row counts, and both writers use CRLF line endings.

Use `LytFile::parse_compatible` for retail inspection when a valid layout ends at `donelayout` and has text after it. It returns the first ignored non-comment line. Use `VisFile::parse_compatible` when a retail observer count disagrees with its indented target rows or an unindented observer omits its count. It keeps the indented targets and reports each recovered count by source line. Both methods leave the input bytes intact. The ordinary writers emit canonical output. Use `LytDocument::parse` or
`parse_compatible`, then `set_position` and `to_bytes_preserving_source`,
when only a room, track, obstacle or door hook position should change. The
document preserves the exact input when you make no edits. Updating a room
position in LYT doesn't relocate its separate WOK or other resources.

**Binary string fields use a lossless encoding.** Bytes decode through a total, reversible
Latin-1 mapping, so `encode(decode(x)) == x` holds for all 256 values. Real
CP1252 cannot promise that — five of its byte values are undefined, and any
character outside its repertoire has nowhere to go. Presentation is a separate
concern: a display layer can remap the 0x80–0x9F range for output, as long as
that mapping never reaches a write path.

**Strictness is the default, leniency is opt-in.** `GffFile::parse` accepts
what the original Delphi TSLPatcher accepted, so a patcher built on this crate
rejects the same files it always did. `parse_with` and `GffParseOptions` let a
read-only tool accept more — V3.3 headers, `StrRef` fields — without changing
what anyone else sees.

**Errors carry a subsystem and a code**, rendering as `(GFF-1)` or `(2DA-8)`.
That is the form mod authors have been reading in install logs for twenty
years, and it is preserved deliberately.

## Status

Early. The API is not stable yet, and `kotor-formats` is not published to
crates.io — depend on it by git tag or path.
