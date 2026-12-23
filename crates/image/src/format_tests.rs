use std::mem::{offset_of, size_of};

use bytemuck::bytes_of;

use super::*;
use crate::program_tables::{NUMBER_OF_PROGRAM_TABLES, PROGRAM_TABLES_MAGIC, ProgramTablesHeader};

#[test]
fn format_record_sizes_and_offsets() {
    assert_eq!(size_of::<RecordedOptions>(), 16);
    assert_eq!(size_of::<ImageHeapOptions>(), 16);
    assert_eq!(size_of::<ImageSectionRange>(), 8);
    assert_eq!(size_of::<ImageCounts>(), 8);
    assert_eq!(size_of::<ImageCodeRanges>(), 40);
    assert_eq!(size_of::<ImageNumberRanges>(), 28);
    assert_eq!(size_of::<ImageHeader>(), 584);
    assert_eq!(IMAGE_HEADER_SIZE_V5, 576);
    assert_eq!(size_of::<ImageFrame>(), 8);
    assert_eq!(size_of::<ImageInnerEntry>(), 8);
    assert_eq!(size_of::<StubAddressInImage>(), 16);
    assert_eq!(size_of::<StubReturnSite>(), 8);
    assert_eq!(size_of::<ImageRegExp>(), 32);
    assert_eq!(size_of::<ImageRegExpHash>(), 8);

    assert_eq!(offset_of!(ImageHeader, magic), 0);
    assert_eq!(offset_of!(ImageHeader, stamp), 8);
    assert_eq!(offset_of!(ImageHeader, identity), 16);
    assert_eq!(offset_of!(ImageHeader, size), 32);
    assert_eq!(offset_of!(ImageHeader, code_offset), 40);
    assert_eq!(offset_of!(ImageHeader, code_size), 48);
    assert_eq!(offset_of!(ImageHeader, address), 56);
    assert_eq!(offset_of!(ImageHeader, executable_size), 64);
    assert_eq!(offset_of!(ImageHeader, format_version), 72);
    assert_eq!(offset_of!(ImageHeader, options), 80);
    assert_eq!(offset_of!(ImageHeader, sections), 112);
    assert_eq!(offset_of!(ImageHeader, counts), 336);
    assert_eq!(offset_of!(ImageHeader, code), 344);
    assert_eq!(offset_of!(ImageHeader, flags), 384);
    assert_eq!(offset_of!(ImageHeader, entries_used), 388);
    assert_eq!(offset_of!(ImageHeader, single_return_sites), 472);
    assert_eq!(offset_of!(ImageHeader, number_of_stubs_found_by_key), 552);
    assert_eq!(offset_of!(ImageHeader, numbers), 556);
    assert_eq!(ImageSection::ALL.len(), 28);
    assert_eq!(ImageSection::ProgramTables as usize, 22);
    assert_eq!(ImageSection::SlotHandlers as usize, 26);
    assert_eq!(ImageSection::InlinedStrings as usize, 27);
    assert_eq!(NUMBER_OF_PROGRAM_TABLES, 103);
}

/// Builds a minimal valid image: empty `Functions`/`FunctionStarts`/`CodeGranules`,
/// a `ProgramTables` header, and every other section empty. Returns the native
/// (format-6) header and the image bytes with that header written in.
fn build_minimal_image() -> (ImageHeader, Vec<u8>) {
    let page = MIN_IMAGE_PAGE_SIZE as usize;
    let total_size = page * 2;
    let mut image = vec![0u8; total_size];

    let mut header = ImageHeader::zeroed();
    header.magic = IMAGE_MAGIC;
    header.format_version = IMAGE_FORMAT_VERSION;
    header.size = total_size as u64;
    header.code_offset = page as u64;
    header.code_size = page as u64;
    header.executable_size = page as u64;
    header.options.image_form = 1;
    header.code.code_granule_shift = 6;
    header.code.reg_exp_code_offset = page as u32;
    header.code.constants_offset = page as u32;
    header.code.constants_size = 0;

    // Place empty Functions (3 head words = 12 bytes), FunctionStarts (2 words = 8 bytes),
    // CodeGranules (1 word = 4 bytes), ProgramTables (892 bytes) cleanly aligned at 16 B.
    let mut cursor = size_of::<ImageHeader>();
    let mut alloc = |section: ImageSection, len: usize| -> usize {
        cursor = cursor.next_multiple_of(IMAGE_SECTION_ALIGNMENT);
        header.sections[section as usize] = ImageSectionRange {
            offset: cursor as u32,
            size: len as u32,
        };
        let start = cursor;
        cursor += len;
        start
    };

    for section in ImageSection::ALL {
        match section {
            ImageSection::Functions => {
                let start = alloc(section, 12);
                image[start..start + 12].fill(0);
            }
            ImageSection::FunctionStarts => {
                alloc(section, 8);
            }
            ImageSection::CodeGranules => {
                alloc(section, 4);
            }
            ImageSection::ProgramTables => {
                let start = alloc(section, size_of::<ProgramTablesHeader>());
                let mut pt = ProgramTablesHeader::zeroed();
                pt.magic = PROGRAM_TABLES_MAGIC;
                image[start..start + size_of::<ProgramTablesHeader>()]
                    .copy_from_slice(bytes_of(&pt));
            }
            _ => {
                alloc(section, 0);
            }
        }
    }

    image[..size_of::<ImageHeader>()].copy_from_slice(bytes_of(&header));
    (header, image)
}

#[test]
fn parses_minimal_valid_format6_image() {
    let (_header, image) = build_minimal_image();
    let parsed = AotImage::parse(&image).expect("minimal format-6 image should validate");
    assert_eq!(parsed.header().format_version, IMAGE_FORMAT_VERSION);
    assert_eq!(parsed.form(), ImageForm::PositionIndependent);
    assert!(parsed.decode_function_starts().expect("starts").is_empty());
    assert_eq!(parsed.image_functions().expect("functions").count(), 0);
    assert!(
        parsed
            .section_bytes(ImageSection::InlinedStrings)
            .is_empty()
    );
}

#[test]
fn widens_and_parses_minimal_valid_format5_image() {
    // A format-5 header has no trailing InlinedStrings section, so it is one
    // ImageSectionRange shorter. Rewrite the native header region of a minimal
    // image into that layout, keeping the section data at its original offsets.
    let (mut header, image) = build_minimal_image();
    header.format_version = IMAGE_FORMAT_VERSION_V5;
    let native = bytes_of(&header);
    let v6_sections_end = offset_of!(ImageHeader, counts);
    let v5_sections_end = v6_sections_end - size_of::<ImageSectionRange>();

    let mut v5_image = image;
    v5_image[..v5_sections_end].copy_from_slice(&native[..v5_sections_end]);
    v5_image[v5_sections_end..IMAGE_HEADER_SIZE_V5].copy_from_slice(&native[v6_sections_end..]);
    v5_image[IMAGE_HEADER_SIZE_V5..size_of::<ImageHeader>()].fill(0);

    let parsed =
        AotImage::parse(&v5_image).expect("minimal format-5 image should widen and validate");
    assert_eq!(parsed.header().format_version, IMAGE_FORMAT_VERSION_V5);
    assert_eq!(parsed.form(), ImageForm::PositionIndependent);
    // A field in the shifted suffix lands correctly after widening.
    assert_eq!(
        parsed.header().code.reg_exp_code_offset,
        MIN_IMAGE_PAGE_SIZE as u32
    );
    assert_eq!(parsed.image_functions().expect("functions").count(), 0);
    assert!(
        parsed
            .section_bytes(ImageSection::InlinedStrings)
            .is_empty()
    );
}

#[test]
fn decodes_function_starts_narrow_and_wide_groups() {
    // 2 functions: 1 group (32-function stride), 2 step words = (2 + 2) / 2 = 2 words, 1 group word = 1 word.
    let mut bytes = Vec::new();
    // steps: [0, 64]
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&64u16.to_le_bytes());
    // padding u16 for (2+2)/2 = 2 u32 words -> 4 bytes already = 1 u32, need 1 more u32 for step word 1
    bytes.extend_from_slice(&0u32.to_le_bytes());
    // group 0 base = 0x100
    bytes.extend_from_slice(&0x100u32.to_le_bytes());

    let starts = FunctionStarts::decode(&bytes, 2).expect("decode narrow starts");
    assert_eq!(starts, vec![0x100, 0x140]);
}

#[test]
fn decodes_image_frame_bitfields() {
    let frame = ImageFrame {
        callee_save_registers: 0x0001_0003,
        callee_saves_start: (2 << 6) | 4 | ImageFrame::LIES_BELOW_SPILLED_ARGUMENTS_BIT,
        frame_size_in_units: 6,
    };
    assert_eq!(frame.frame_size_in_bytes(), 96);
    assert!(frame.has_frame_record());
    assert!(frame.lies_below_spilled_arguments());
    assert!(!frame.is_empty());
    assert_eq!(frame.start_of_callee_saves(), 4);
    assert_eq!(frame.bytes_above_frame_record(), 32);
}
