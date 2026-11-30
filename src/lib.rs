#[cfg(not(target_arch = "x86"))]
compile_error!("Build Anywhere only supports the 32-bit Patrician 3 executable");

use std::{
    ffi::c_void,
    mem, ptr,
    sync::atomic::{AtomicU32, Ordering},
};

use hooklet::windows::x86::replace_slice_rwx;
use log::{debug, error, info};
mod game_data;

use game_data::{facility_id, town_ground};

const PREFERRED_IMAGE_BASE: u32 = 0x0040_0000;
const BUILD_PREVIEW_CHECK: u32 = 0x0047_b8c0;
const SITE_VALIDATE_SITE: u32 = 0x004f_9c80;
const PREVIEW_VALIDATE_SITE: u32 = 0x004f_d020;
const VALIDATE_SITE: u32 = 0x004f_cbd0;
const MUTATE_SITE: u32 = 0x004f_b9c0;
const SITE_VALIDATE_CALLS: [u32; 2] = [0x0051_fd3f, 0x0051_fd8b];
const PREVIEW_VALIDATE_CALLS: [u32; 4] = [0x0047_b9ce, 0x0047_b9eb, 0x0047_ba60, 0x0047_bc93];
const BUILD_PREVIEW_CALLS: [u32; 4] = [0x0058_7bfc, 0x0058_be03, 0x0058_cd48, 0x0059_2e38];
const VALIDATE_CALL: u32 = 0x0052_197d;
const MUTATE_CALLS: [u32; 11] = [
    0x0052_1b80,
    0x0052_1bef,
    0x0052_1c2b,
    0x0052_1ce5,
    0x0052_1d27,
    0x0052_20b7,
    0x0052_2143,
    0x0052_21a1,
    0x0052_21f9,
    0x0052_2226,
    0x0052_2271,
];

const BUILDING_DIRECTION_TABLE: u32 = 0x0067_2f84;
const BUILDING_WIDTH_TABLE: u32 = 0x0067_2f64;
const BUILDING_HEIGHT_TABLE: u32 = 0x0067_2f74;
const TOWN_COUNT: u32 = 0x006d_e4b0;
const TOWN_DATA_TABLE: u32 = 0x006d_e508;
const TOWN_RECORD_STRIDE: usize = 0x9f8;
const TOWN_MAP_OFFSET: usize = 0x7a4;

static IMAGE_BASE: AtomicU32 = AtomicU32::new(0);

type CanBuildFn = unsafe extern "thiscall" fn(*mut u8, u32, u32, u32, i32) -> u32;
type CanBuildSiteFn = unsafe extern "thiscall" fn(*mut u8, *mut u8, *mut u8, u32, u32, u32) -> u32;
type CanPreviewBuildFn = unsafe extern "thiscall" fn(*mut u8, u32, u32, u32, i32) -> u32;
type BuildPreviewFn = unsafe extern "thiscall" fn(*mut u8, u32, u32, u32) -> u32;
type PlaceBuildingFn = unsafe extern "thiscall" fn(*mut u8, u32, u32, u32, u32, i32);

#[derive(Clone, Copy)]
enum TerrainProfile {
    DryLand,
    Shore,
}

#[derive(Clone, Copy)]
enum SiteMarker {
    Mask(u8),
    Ground(u8),
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(module_name: *const u16) -> *mut c_void;
}

#[no_mangle]
pub unsafe extern "C" fn start() -> u32 {
    let _ = log::set_logger(&win_dbg_logger::DEBUGGER_LOGGER);
    log::set_max_level(log::LevelFilter::Debug);

    match install_hooks() {
        Ok(()) => {
            info!("Build Anywhere hooks installed");
            0
        }
        Err(message) => {
            error!("Build Anywhere was not installed: {message}");
            1
        }
    }
}

unsafe fn install_hooks() -> Result<(), String> {
    let image_base = GetModuleHandleW(ptr::null()) as usize;
    if image_base == 0 || image_base > u32::MAX as usize {
        return Err("the main executable is not a 32-bit image".to_owned());
    }
    let image_base = image_base as u32;
    validate_image(image_base)?;

    let site_validator = image_address(image_base, SITE_VALIDATE_SITE);
    let preview_validator = image_address(image_base, PREVIEW_VALIDATE_SITE);
    let validator = image_address(image_base, VALIDATE_SITE);
    let mutator = image_address(image_base, MUTATE_SITE);
    let site_validate_hook = can_build_site_anywhere as *const () as usize as u32;
    let preview_validate_hook = preview_build_anywhere as *const () as usize as u32;
    let build_preview_hook = preview_build_site_anywhere as *const () as usize as u32;
    let validate_hook = can_build_anywhere as *const () as usize as u32;
    let mutate_hook = place_building_anywhere as *const () as usize as u32;

    let mut patches = Vec::with_capacity(SITE_VALIDATE_CALLS.len() + PREVIEW_VALIDATE_CALLS.len() + BUILD_PREVIEW_CALLS.len() + 1 + MUTATE_CALLS.len());
    patches.extend(SITE_VALIDATE_CALLS.iter().copied().map(|site| (site, site_validator, site_validate_hook)));
    patches.extend(
        PREVIEW_VALIDATE_CALLS
            .iter()
            .copied()
            .map(|site| (site, preview_validator, preview_validate_hook)),
    );
    let build_preview_validator = image_address(image_base, BUILD_PREVIEW_CHECK);
    patches.extend(
        BUILD_PREVIEW_CALLS
            .iter()
            .copied()
            .map(|site| (site, build_preview_validator, build_preview_hook)),
    );
    patches.push((VALIDATE_CALL, validator, validate_hook));
    patches.extend(MUTATE_CALLS.iter().copied().map(|site| (site, mutator, mutate_hook)));

    for &(site_va, expected_target, _) in &patches {
        let site = image_address(image_base, site_va);
        let actual_target = read_call_target(site).ok_or_else(|| format!("expected an x86 call instruction at {site_va:#010x}"))?;
        if actual_target != expected_target {
            return Err(format!(
                "call at {site_va:#010x} targets {actual_target:#010x}, expected {expected_target:#010x}"
            ));
        }
    }

    IMAGE_BASE.store(image_base, Ordering::Release);
    debug!("Validated executable image at {image_base:#010x}");

    let mut installed = Vec::with_capacity(patches.len());
    for &(site_va, expected_target, replacement) in &patches {
        let site = image_address(image_base, site_va);
        let expected = make_call(site, expected_target);
        let replacement = make_call(site, replacement);
        match replace_slice_rwx(site, &replacement) {
            Ok(old) if old == expected => installed.push((site, old)),
            Ok(old) => {
                let _ = replace_slice_rwx(site, &old);
                rollback(&installed);
                IMAGE_BASE.store(0, Ordering::Release);
                return Err(format!("bytes changed while installing the hook at {site_va:#010x}"));
            }
            Err(error) => {
                rollback(&installed);
                IMAGE_BASE.store(0, Ordering::Release);
                return Err(format!("could not patch {site_va:#010x}: {error:?}"));
            }
        }
    }

    info!(
        "Installed {} early site checks, {} building previews, {} preview checks, one placement check, and {} placement hooks",
        SITE_VALIDATE_CALLS.len(),
        BUILD_PREVIEW_CALLS.len(),
        PREVIEW_VALIDATE_CALLS.len(),
        MUTATE_CALLS.len()
    );
    Ok(())
}

unsafe fn validate_image(image_base: u32) -> Result<(), String> {
    let base = image_base as *const u8;
    if ptr::read_unaligned(base as *const u16) != 0x5a4d {
        return Err("the main module has no DOS executable header".to_owned());
    }

    let pe_offset = ptr::read_unaligned(base.add(0x3c) as *const u32) as usize;
    if pe_offset > 0x1000 || ptr::read_unaligned(base.add(pe_offset) as *const u32) != 0x0000_4550 {
        return Err("the main module has no valid PE header".to_owned());
    }

    let optional_header = base.add(pe_offset + 24);
    let magic = ptr::read_unaligned(optional_header as *const u16);
    let image_size = ptr::read_unaligned(optional_header.add(56) as *const u32);
    if magic != 0x10b {
        return Err("the main executable is not PE32".to_owned());
    }

    let required_end = [
        SITE_VALIDATE_CALLS[SITE_VALIDATE_CALLS.len() - 1] + 5,
        PREVIEW_VALIDATE_CALLS[PREVIEW_VALIDATE_CALLS.len() - 1] + 5,
        BUILD_PREVIEW_CALLS[BUILD_PREVIEW_CALLS.len() - 1] + 5,
        VALIDATE_CALL + 5,
        MUTATE_CALLS[MUTATE_CALLS.len() - 1] + 5,
        BUILDING_DIRECTION_TABLE + 0x30,
        BUILDING_WIDTH_TABLE + 0x40,
        BUILDING_HEIGHT_TABLE + 0x40,
        TOWN_COUNT + 4,
        TOWN_DATA_TABLE + 4,
    ]
    .into_iter()
    .max()
    .expect("the patch address list is non-empty");
    if image_size <= required_end - PREFERRED_IMAGE_BASE {
        return Err("the executable image is too small for the supported patch sites".to_owned());
    }

    Ok(())
}

unsafe fn read_call_target(site: u32) -> Option<u32> {
    let bytes = ptr::slice_from_raw_parts(site as *const u8, 5);
    let bytes = &*bytes;
    if bytes[0] != 0xe8 {
        return None;
    }
    let displacement = i32::from_le_bytes(bytes[1..5].try_into().ok()?);
    Some(site.wrapping_add(5).wrapping_add(displacement as u32))
}

fn make_call(site: u32, target: u32) -> [u8; 5] {
    let displacement = target.wrapping_sub(site.wrapping_add(5));
    let mut bytes = [0xe8, 0, 0, 0, 0];
    bytes[1..].copy_from_slice(&displacement.to_le_bytes());
    bytes
}

fn image_address(image_base: u32, preferred_address: u32) -> u32 {
    image_base.wrapping_add(preferred_address.wrapping_sub(PREFERRED_IMAGE_BASE))
}

unsafe fn rollback(installed: &[(u32, [u8; 5])]) {
    for (address, bytes) in installed.iter().rev() {
        if replace_slice_rwx(*address, bytes).is_err() {
            error!("Failed to roll back a partial placement hook at {address:#010x}");
        }
    }
}

unsafe extern "thiscall" fn can_build_anywhere(map: *mut u8, x: u32, y: u32, building: u32, orientation: i32) -> u32 {
    let Some(image_base) = active_image_base() else {
        return 0;
    };
    let original: CanBuildFn = mem::transmute(image_address(image_base, VALIDATE_SITE) as usize);
    let building_id = building as u8;
    let x = x as u8;
    let y = y as u8;

    let Some(terrain) = terrain_profile(building_id) else {
        return original(map, x as u32, y as u32, building, orientation);
    };

    {
        let Some((x_extent, y_extent, _)) = map_layout(map) else {
            return 0;
        };
        if x as usize >= x_extent || y as usize >= y_extent {
            return 0;
        }
    }

    let normal_result = original(map, x as u32, y as u32, building_id as u32, orientation);
    if normal_result as u8 != 0 {
        return normal_result;
    }

    u32::from(footprint_is_clear(image_base, map, x, y, building_id, terrain))
}

unsafe extern "thiscall" fn preview_build_anywhere(map: *mut u8, building: u32, x: u32, y: u32, mode: i32) -> u32 {
    let Some(image_base) = active_image_base() else {
        return 0;
    };
    let original: CanPreviewBuildFn = mem::transmute(image_address(image_base, PREVIEW_VALIDATE_SITE) as usize);
    let original_result = original(map, building, x, y, mode);
    if original_result as u8 != 0 {
        return original_result;
    }

    let Ok(building_id) = u8::try_from(building) else {
        return original_result;
    };
    let Some(terrain) = terrain_profile(building_id) else {
        return original_result;
    };
    let x = x as u8;
    let y = y as u8;
    let Some((x_extent, y_extent, _)) = map_layout(map) else {
        return 0;
    };
    if x as usize >= x_extent || y as usize >= y_extent {
        return 0;
    }

    if footprint_is_clear(image_base, map, x, y, building_id, terrain) {
        preview_build_result(building_id)
    } else {
        0
    }
}

unsafe extern "thiscall" fn preview_build_site_anywhere(context: *mut u8, town: u32, x: u32, y: u32) -> u32 {
    let Some(image_base) = active_image_base() else {
        return 0;
    };
    if context.is_null() {
        return 0;
    }
    let original: BuildPreviewFn = mem::transmute(image_address(image_base, BUILD_PREVIEW_CHECK) as usize);
    let original_result = original(context, town, x, y);
    if original_result as u8 != 0 {
        return original_result;
    }

    let building_id = ptr::read_unaligned(context.add(0x1070) as *const u32) as u8;
    let Some(terrain) = terrain_profile(building_id) else {
        return original_result;
    };
    let town_count = ptr::read_unaligned(image_address(image_base, TOWN_COUNT) as *const u32);
    let town_data = ptr::read_unaligned(image_address(image_base, TOWN_DATA_TABLE) as *const *mut u8);
    let Some(map) = town_map_by_index(town_data, town_count, town) else {
        return 0;
    };
    let x = x as u8;
    let y = y as u8;
    let Some((x_extent, y_extent, _)) = map_layout(map) else {
        return 0;
    };
    if x as usize >= x_extent || y as usize >= y_extent {
        return 0;
    }

    u32::from(footprint_is_clear(image_base, map, x, y, building_id, terrain))
}

unsafe extern "thiscall" fn can_build_site_anywhere(map: *mut u8, x: *mut u8, y: *mut u8, building: u32, mode: u32, shoreline: u32) -> u32 {
    let Some(image_base) = active_image_base() else {
        return 0;
    };
    let original: CanBuildSiteFn = mem::transmute(image_address(image_base, SITE_VALIDATE_SITE) as usize);
    let normal_result = original(map, x, y, building, mode, shoreline);
    if normal_result as u8 != 0 {
        return normal_result;
    }

    let Ok(building_id) = u8::try_from(building) else {
        return normal_result;
    };
    let Some(terrain) = terrain_profile(building_id) else {
        return normal_result;
    };
    if x.is_null() || y.is_null() {
        return normal_result;
    }

    let x = ptr::read(x);
    let y = ptr::read(y);
    let Some((x_extent, y_extent, _)) = map_layout(map) else {
        return 0;
    };
    if x as usize >= x_extent || y as usize >= y_extent {
        return 0;
    }

    u32::from(footprint_is_clear(image_base, map, x, y, building_id, terrain))
}

unsafe extern "thiscall" fn place_building_anywhere(map: *mut u8, x: u32, y: u32, extra: u32, building: u32, orientation: i32) {
    let Some(image_base) = active_image_base() else {
        return;
    };
    let original: PlaceBuildingFn = mem::transmute(image_address(image_base, MUTATE_SITE) as usize);
    let building_id = building as u8;

    let Some(terrain) = terrain_profile(building_id) else {
        original(map, x, y, extra, building, orientation);
        return;
    };

    let x = x as u8;
    let y = y as u8;
    let Some((cell, marker)) = site_cell_and_marker(image_base, map, x, y, building_id, orientation) else {
        original(map, x as u32, y as u32, extra, building_id as u32, orientation);
        return;
    };

    let current = ptr::read(cell);
    if marker_matches(marker, current) || !footprint_is_clear(image_base, map, x, y, building_id, terrain) {
        original(map, x as u32, y as u32, extra, building_id as u32, orientation);
        return;
    }

    ptr::write(cell, apply_marker(marker, current));
    original(map, x as u32, y as u32, extra, building_id as u32, orientation);

    let placed_cell = (current & 0x8b) | 0x0b;
    if ptr::read(cell) != placed_cell {
        ptr::write(cell, current);
    }
}

fn active_image_base() -> Option<u32> {
    match IMAGE_BASE.load(Ordering::Acquire) {
        0 => None,
        base => Some(base),
    }
}

fn terrain_profile(building_id: u8) -> Option<TerrainProfile> {
    match building_id as u16 {
        id if id == facility_id::FISHERMANS_HOUSE as u16 || id == 0x25 => Some(TerrainProfile::Shore),
        id if id == facility_id::HUNTING_LODGE as u16 || (facility_id::BREWERY as u16..=facility_id::HEMP_FARM as u16).contains(&id) => {
            Some(TerrainProfile::DryLand)
        }
        0x15..=0x1e | 0x21..=0x24 | 0x26..=0x2c | 0x2f | 0x34..=0x35 => Some(TerrainProfile::DryLand),
        _ => None,
    }
}

fn preview_build_result(building_id: u8) -> u32 {
    if (0x15..=0x1e).contains(&building_id) {
        3
    } else {
        1
    }
}

unsafe fn site_cell_and_marker(image_base: u32, map: *mut u8, x: u8, y: u8, building_id: u8, orientation: i32) -> Option<(*mut u8, SiteMarker)> {
    let (x_extent, y_extent, data) = map_layout(map)?;
    if x as usize >= x_extent || y as usize >= y_extent {
        return None;
    }

    let marker = site_marker(image_base, building_id, orientation)?;
    let index = (x as usize).checked_mul(y_extent)?.checked_add(y as usize)?;
    Some((data.add(index), marker))
}

unsafe fn site_marker(image_base: u32, building_id: u8, orientation: i32) -> Option<SiteMarker> {
    match building_id {
        0x05 => Some(SiteMarker::Ground(town_ground::FISHER_SITE)),
        0x15..=0x1e => Some(SiteMarker::Mask(if orientation as i8 == -0x20 { 0xa2 } else { 0xa1 })),
        0x28 => Some(SiteMarker::Mask(0xa0)),
        0x04 | 0x06..=0x14 => direction_marker(image_base, building_id, 0x20),
        0x21..=0x2c | 0x2f | 0x34..=0x35 => direction_marker(image_base, building_id, 0xa0),
        _ => None,
    }
}

unsafe fn direction_marker(image_base: u32, building_id: u8, base_mask: u8) -> Option<SiteMarker> {
    let direction = ptr::read(image_address(image_base, BUILDING_DIRECTION_TABLE + building_id as u32) as *const u8);
    if direction >= 8 {
        return None;
    }
    Some(SiteMarker::Mask((1u8 << direction) | base_mask))
}

fn marker_matches(marker: SiteMarker, cell: u8) -> bool {
    match marker {
        SiteMarker::Mask(mask) => cell & mask == mask,
        SiteMarker::Ground(ground) => cell & 0x3f == ground,
    }
}

fn apply_marker(marker: SiteMarker, cell: u8) -> u8 {
    match marker {
        SiteMarker::Mask(mask) => cell | mask,
        SiteMarker::Ground(ground) => (cell & 0xc0) | ground,
    }
}

unsafe fn footprint_is_clear(image_base: u32, map: *mut u8, x: u8, y: u8, building_id: u8, terrain: TerrainProfile) -> bool {
    let Some((x_extent, y_extent, data)) = map_layout(map) else {
        return false;
    };
    let row_stride = y_extent;

    let (width, height) = if building_id == 0x28 {
        (1, 1)
    } else {
        let direction = ptr::read(image_address(image_base, BUILDING_DIRECTION_TABLE + building_id as u32) as *const u8);
        if direction >= 64 {
            return false;
        }
        let width = ptr::read(image_address(image_base, BUILDING_WIDTH_TABLE + direction as u32) as *const i8) as i32;
        let height = ptr::read(image_address(image_base, BUILDING_HEIGHT_TABLE + direction as u32) as *const i8) as i32;
        (width, height)
    };
    if !(1..=16).contains(&width) || !(1..=16).contains(&height) {
        return false;
    }

    let mut row_x = x as i32;
    let mut row_y = y as i32;
    let mut touches_water = false;
    for _ in 0..height {
        let previous_y = row_y - 1;
        let mut tile_x = row_x;
        let mut tile_y = row_y;
        for _ in 0..width {
            if tile_x < 0 || tile_x >= x_extent as i32 || tile_y < 0 || tile_y >= y_extent as i32 {
                return false;
            }
            let index = (tile_x as usize).checked_mul(row_stride).and_then(|row| row.checked_add(tile_y as usize));
            let Some(index) = index else {
                return false;
            };
            let cell = ptr::read(data.add(index));
            if !terrain_compatible(cell, terrain) {
                return false;
            }
            if matches!(terrain, TerrainProfile::Shore) {
                touches_water |= has_adjacent_water(data, row_stride, x_extent, y_extent, tile_x, tile_y);
            }
            tile_x += tile_y & 1;
            tile_y -= 1;
        }
        row_x -= previous_y & 1;
        row_y = previous_y;
    }

    !matches!(terrain, TerrainProfile::Shore) || touches_water
}

unsafe fn has_adjacent_water(data: *const u8, row_stride: usize, x_extent: usize, y_extent: usize, x: i32, y: i32) -> bool {
    for delta_x in -1..=1 {
        for delta_y in -1..=1 {
            if delta_x == 0 && delta_y == 0 {
                continue;
            }
            let neighbor_x = x + delta_x;
            let neighbor_y = y + delta_y;
            if neighbor_x < 0 || neighbor_x >= x_extent as i32 || neighbor_y < 0 || neighbor_y >= y_extent as i32 {
                continue;
            }
            let index = neighbor_x as usize * row_stride + neighbor_y as usize;
            if ptr::read(data.add(index)) & 0x3f == 0x0c {
                return true;
            }
        }
    }
    false
}

unsafe fn map_layout(map: *mut u8) -> Option<(usize, usize, *mut u8)> {
    if map.is_null() {
        return None;
    }
    let x_extent = ptr::read_unaligned(map.add(0x04) as *const u32) as usize;
    let y_extent = ptr::read_unaligned(map.add(0x08) as *const u32) as usize;
    let data = ptr::read_unaligned(map.add(0x68) as *const *mut u8);
    if !(1..=512).contains(&x_extent) || !(1..=512).contains(&y_extent) || data.is_null() {
        return None;
    }
    Some((x_extent, y_extent, data))
}

unsafe fn town_map_by_index(town_data: *mut u8, town_count: u32, town_index: u32) -> Option<*mut u8> {
    if town_data.is_null() || town_index >= town_count {
        return None;
    }

    let record_offset = (town_index as usize).checked_mul(TOWN_RECORD_STRIDE)?;
    Some(town_data.add(record_offset.checked_add(TOWN_MAP_OFFSET)?))
}

fn terrain_compatible(cell: u8, terrain: TerrainProfile) -> bool {
    match terrain {
        TerrainProfile::DryLand | TerrainProfile::Shore => is_dry_land(cell),
    }
}

fn is_dry_land(cell: u8) -> bool {
    let ground = cell & 0x3f;
    if matches!(
        ground,
        value if value == town_ground::BORDER as u8
            || value == town_ground::WALL as u8
            || value == town_ground::WALL_2 as u8
            || value == town_ground::COASTAL_BUILDING as u8
            || value == town_ground::WATER as u8
            || value == town_ground::WALL_ADJACENT as u8
    ) {
        return false;
    }

    if cell & 0x80 != 0 {
        return cell == town_ground::INNER_SITE as u8 || ground & town_ground::ENTERPRISE_SITE_INNER_WALLS_IF_ADJACENT as u8 != 0;
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_uses_town_array_index_for_map_lookup() {
        let mut towns = vec![0; 3 * TOWN_RECORD_STRIDE];
        for (index, raw_id) in [9, 14, 2].into_iter().enumerate() {
            towns[index * TOWN_RECORD_STRIDE + 0x2c1] = raw_id;
        }

        unsafe {
            let map = town_map_by_index(towns.as_mut_ptr(), 3, 1).expect("index is within the town table");
            let map_offset = map.offset_from(towns.as_mut_ptr()) as usize;
            assert_eq!(map_offset, TOWN_RECORD_STRIDE + TOWN_MAP_OFFSET);
            assert!(town_map_by_index(towns.as_mut_ptr(), 3, 3).is_none());
        }
    }

    #[test]
    fn workshop_accepts_unmarked_outer_city_land() {
        assert!(matches!(terrain_profile(facility_id::WORKSHOP as u8), Some(TerrainProfile::DryLand)));
        assert!(terrain_compatible(0x10, TerrainProfile::DryLand));
        assert!(terrain_compatible(town_ground::UNUSABLE as u8, TerrainProfile::DryLand));
        assert!(terrain_compatible(0x1e, TerrainProfile::DryLand));
    }

    #[test]
    fn land_buildings_reject_water_walls_and_occupied_cells() {
        for cell in [
            town_ground::BORDER as u8,
            town_ground::WALL as u8,
            town_ground::WALL_2 as u8,
            town_ground::COASTAL_BUILDING as u8,
            town_ground::WATER as u8,
            town_ground::WALL_ADJACENT as u8,
            town_ground::STREET_INNER_WALLS as u8,
            town_ground::STREET_ADJACENT as u8,
            0x8b,
            0x8d,
            0x9e,
            0x9f,
        ] {
            assert!(!terrain_compatible(cell, TerrainProfile::DryLand), "cell {cell:#04x}");
        }
    }

    #[test]
    fn houses_and_fisheries_stay_on_land() {
        for building in [0x15, 0x1d, 0x1e] {
            let profile = terrain_profile(building).expect("house is supported");
            assert!(terrain_compatible(0x10, profile));
            assert!(!terrain_compatible(town_ground::WATER as u8, profile));
        }

        for building in [facility_id::FISHERMANS_HOUSE as u8, 0x25] {
            let profile = terrain_profile(building).expect("fishery is supported");
            assert!(matches!(profile, TerrainProfile::Shore));
            assert!(terrain_compatible(town_ground::FISHER_SITE as u8, profile));
            assert!(!terrain_compatible(town_ground::WATER as u8, profile));
        }
    }

    #[test]
    fn supported_building_operations_have_terrain_rules() {
        for building in (0x04..=0x14).chain(0x15..=0x1e).chain(0x21..=0x24).chain(0x26..=0x2c).chain([0x2f, 0x34, 0x35]) {
            let profile = terrain_profile(building).unwrap_or_else(|| panic!("missing terrain profile for {building:#04x}"));
            if building == facility_id::FISHERMANS_HOUSE as u8 {
                assert!(matches!(profile, TerrainProfile::Shore));
            } else {
                assert!(matches!(profile, TerrainProfile::DryLand), "operation {building:#04x}");
            }
        }
        for building in [0x1f, 0x20, 0x2d, 0x2e, 0x30, 0x31, 0x32, 0x33] {
            assert!(terrain_profile(building).is_none(), "special operation {building:#04x}");
        }
        assert!(matches!(terrain_profile(0x25), Some(TerrainProfile::Shore)));
    }

    #[test]
    fn warehouse_and_well_use_their_native_site_markers() {
        unsafe {
            let vertical_house_site = site_marker(0, 0x1e, 0x20).expect("warehouse has a site marker");
            let horizontal_house_site = site_marker(0, 0x1e, -0x20).expect("warehouse has a site marker");
            let well_site = site_marker(0, 0x28, 0).expect("well has a site marker");

            assert!(marker_matches(vertical_house_site, town_ground::HOUSE_SITE_VERTICAL as u8));
            assert!(marker_matches(horizontal_house_site, town_ground::HOUSE_SITE_HORIZONTAL as u8));
            assert!(marker_matches(well_site, 0xa0));
            assert!(!marker_matches(well_site, 0x20));
        }
    }

    #[test]
    fn valid_preview_preserves_the_games_residential_orientation_state() {
        assert_eq!(preview_build_result(facility_id::WORKSHOP as u8), 1);
        assert_eq!(preview_build_result(0x15), 3);
        assert_eq!(preview_build_result(0x1e), 3);
    }

    #[test]
    fn open_inner_sites_and_site_markers_remain_buildable() {
        for cell in [
            town_ground::INNER_SITE as u8,
            town_ground::ENTERPRISE_SITE_INNER_WALLS_IF_ADJACENT as u8,
            0xa0,
            town_ground::ENTERPRISE_SITE as u8,
            town_ground::HOUSE_SITE_VERTICAL as u8,
            town_ground::HOUSE_SITE_HORIZONTAL as u8,
        ] {
            assert!(terrain_compatible(cell, TerrainProfile::DryLand), "cell {cell:#04x}");
        }
    }

    #[test]
    fn fishery_requires_adjacent_water() {
        let dry_cells = [0x10; 4];
        let coastal_cells = [0x10, 0x10, town_ground::WATER as u8, 0x10];

        unsafe {
            assert!(!has_adjacent_water(dry_cells.as_ptr(), 2, 2, 2, 0, 0));
            assert!(has_adjacent_water(coastal_cells.as_ptr(), 2, 2, 2, 0, 0));
        }
    }
}
