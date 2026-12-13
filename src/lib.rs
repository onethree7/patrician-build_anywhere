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
// Command 0x26 (demolish) is dispatched by `call 0x0053cf50` with the command as `this`.
// Command layout: +0x04 town index, +0x08 owner (player index), +0x0c x, +0x10 y.
const DEMOLISH_COMMAND_CALL: u32 = 0x0053_5baf;
const DEMOLISH_COMMAND_EXECUTE: u32 = 0x0053_cf50;
const DEMOLISH_COMMAND_TOWN: usize = 0x04;
const DEMOLISH_COMMAND_PLAYER: usize = 0x08;
const DEMOLISH_COMMAND_X: usize = 0x0c;
const DEMOLISH_COMMAND_Y: usize = 0x10;
// Town buildings: 8-byte slots at [town+0x75c] (x, y, owner, type, next u16, ...),
// slot count at +0x776, free list at +0x760, and linked lists headed at +0x762..+0x76a.
// The executor only walks the owner's lists and the +0x762 list; city-owned houses
// live in +0x764 (observed in game).
// The town view draws a progress overlay over each of the player's buildings of one
// type with `call 0x0059bc90` (this = town view, args x, y, alpha). The callee looks
// the building's sprite up through the view's cell grid (+0xc30c, u32 cells, row width
// at +0xc314, low word = sprite index) in the sprite table at +0x98 and dereferences it
// unchecked. A building placed off its native site can sit on a cell without a sprite
// (index 0, null), so the draw is skipped there.
const BUILDING_OVERLAY_CALL: u32 = 0x0059_bc4b;
const BUILDING_OVERLAY_DRAW: u32 = 0x0059_bc90;
const TOWN_VIEW_SPRITES: usize = 0x98;
const TOWN_VIEW_CELLS: usize = 0xc30c;
const TOWN_VIEW_ROW_WIDTH: usize = 0xc314;
const TOWN_BUILDING_AT: u32 = 0x0051_f1f0;
const TOWN_BUILDING_SLOT_COUNT: usize = 0x776;
const TOWN_SEARCHED_BUILDING_LIST: usize = 0x762;
const TOWN_BUILDING_LISTS: [usize; 5] = [0x762, 0x764, 0x766, 0x768, 0x76a];
const PLAYER_COUNT: u32 = 0x006d_e4aa;
const CURRENT_PLAYER_ID: u32 = 0x006d_fc14;
// Vtable slot +0x12c (refresh) of the business, single-button and house panels.
const DEMOLITION_PANEL_UPDATE_SLOTS: [(u32, u32); 3] = [(0x0067_7e64, 0x005a_1dc0), (0x0067_85d4, 0x005a_8620), (0x0067_8e5c, 0x005a_f420)];
// Vtable slot +0x124 (open). It registers the action buttons with the UI manager,
// but only for the owner; an unregistered button is neither drawn nor clickable.
// The panels' close methods unregister every action button unconditionally.
const DEMOLITION_PANEL_OPEN_SLOTS: [(u32, u32); 3] = [(0x0067_7e5c, 0x005a_1b60), (0x0067_85cc, 0x005a_8590), (0x0067_8e54, 0x005a_f290)];
const UI_MANAGER_HOLDER: u32 = 0x006d_a5f0;
const UI_MANAGER_GET: u32 = 0x004b_9730;
const UI_MANAGER_REGISTER: u32 = 0x004b_4e30;
// Each panel's per-frame handler opens the native demolition confirmation when this
// child is clicked (0x005afba0, inlined in the house panel) and keeps its enabled
// state in sync with the native demolition preconditions.
const BUSINESS_PANEL_DEMOLITION_BUTTON: usize = 0x27c;
const SINGLE_BUTTON_PANEL_DEMOLITION_BUTTON: usize = 0xac;
const HOUSE_PANEL_DEMOLITION_BUTTON: usize = 0xac;
// House panel: +0x194 sends command 0x28; +0x27c/+0x364 are the rent "-"/"+"
// buttons (command 0x62), whose clicks the game ignores for foreign owners.
const HOUSE_PANEL_OTHER_BUTTONS: [usize; 3] = [0x194, 0x27c, 0x364];
const BUSINESS_PANEL_OWNER: usize = 0x63f;
const HOUSE_PANEL_OWNER: usize = 0x4ad;
const SINGLE_BUTTON_PANEL_BUILDING: usize = 0x1b8;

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
type DemolishCommandFn = unsafe extern "thiscall" fn(*mut u8);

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
    let demolish_executor = image_address(image_base, DEMOLISH_COMMAND_EXECUTE);
    let demolish_hook = demolish_foreign_building as *const () as usize as u32;

    let mut patches = Vec::with_capacity(SITE_VALIDATE_CALLS.len() + PREVIEW_VALIDATE_CALLS.len() + BUILD_PREVIEW_CALLS.len() + 2 + MUTATE_CALLS.len());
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
    patches.push((DEMOLISH_COMMAND_CALL, demolish_executor, demolish_hook));
    patches.push((
        BUILDING_OVERLAY_CALL,
        image_address(image_base, BUILDING_OVERLAY_DRAW),
        draw_building_overlay_if_drawable as *const () as usize as u32,
    ));

    for &(site_va, expected_target, _) in &patches {
        let site = image_address(image_base, site_va);
        let actual_target = read_call_target(site).ok_or_else(|| format!("expected an x86 call instruction at {site_va:#010x}"))?;
        if actual_target != expected_target {
            return Err(format!(
                "call at {site_va:#010x} targets {actual_target:#010x}, expected {expected_target:#010x}"
            ));
        }
    }

    let panel_hooks = demolition_panel_hooks();
    for &(slot_va, expected_function, _) in &panel_hooks {
        let slot = image_address(image_base, slot_va);
        let actual = ptr::read_unaligned(slot as *const u32);
        let expected = image_address(image_base, expected_function);
        if actual != expected {
            return Err(format!(
                "building-panel update slot {slot_va:#010x} points to {actual:#010x}, expected {expected:#010x}"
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

    let mut installed_panel_hooks = Vec::with_capacity(panel_hooks.len());
    for &(slot_va, expected_function, replacement) in &panel_hooks {
        let slot = image_address(image_base, slot_va);
        let expected = image_address(image_base, expected_function).to_le_bytes();
        let replacement = replacement.to_le_bytes();
        match replace_slice_rwx(slot, &replacement) {
            Ok(old) if old == expected => installed_panel_hooks.push((slot, old)),
            Ok(old) => {
                let restore_error = replace_slice_rwx(slot, &old).err();
                rollback_pointer_patches(&installed_panel_hooks);
                rollback(&installed);
                IMAGE_BASE.store(0, Ordering::Release);
                let restore_note = restore_error
                    .map(|error| format!("; restoring the changed panel pointer failed: {error:?}"))
                    .unwrap_or_default();
                return Err(format!(
                    "building-panel update slot {slot_va:#010x} changed while installing the hook; found {old:02x?}{restore_note}"
                ));
            }
            Err(error) => {
                rollback_pointer_patches(&installed_panel_hooks);
                rollback(&installed);
                IMAGE_BASE.store(0, Ordering::Release);
                return Err(format!("could not hook building-panel update slot {slot_va:#010x}: {error:?}"));
            }
        }
    }

    info!(
        "Installed {} early site checks, {} building previews, {} preview checks, one placement check, {} placement hooks, one demolition command hook, one overlay guard, and {} building-panel hooks",
        SITE_VALIDATE_CALLS.len(),
        BUILD_PREVIEW_CALLS.len(),
        PREVIEW_VALIDATE_CALLS.len(),
        MUTATE_CALLS.len(),
        panel_hooks.len()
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
        CURRENT_PLAYER_ID + 4,
        PLAYER_COUNT + 2,
        DEMOLISH_COMMAND_CALL + 5,
        BUILDING_OVERLAY_CALL + 5,
        DEMOLITION_PANEL_UPDATE_SLOTS
            .iter()
            .chain(DEMOLITION_PANEL_OPEN_SLOTS.iter())
            .map(|(address, _)| *address + 4)
            .max()
            .expect("the building-panel hook list is non-empty"),
    ]
    .into_iter()
    .max()
    .expect("the patch address list is non-empty");
    if image_size <= required_end - PREFERRED_IMAGE_BASE {
        return Err("the executable image is too small for the supported patch sites".to_owned());
    }

    Ok(())
}

fn demolition_panel_hooks() -> [(u32, u32, u32); 6] {
    [
        (
            DEMOLITION_PANEL_OPEN_SLOTS[0].0,
            DEMOLITION_PANEL_OPEN_SLOTS[0].1,
            business_panel_open as *const () as usize as u32,
        ),
        (
            DEMOLITION_PANEL_OPEN_SLOTS[1].0,
            DEMOLITION_PANEL_OPEN_SLOTS[1].1,
            single_button_panel_open as *const () as usize as u32,
        ),
        (
            DEMOLITION_PANEL_OPEN_SLOTS[2].0,
            DEMOLITION_PANEL_OPEN_SLOTS[2].1,
            house_panel_open as *const () as usize as u32,
        ),
        (
            DEMOLITION_PANEL_UPDATE_SLOTS[0].0,
            DEMOLITION_PANEL_UPDATE_SLOTS[0].1,
            business_panel_update as *const () as usize as u32,
        ),
        (
            DEMOLITION_PANEL_UPDATE_SLOTS[1].0,
            DEMOLITION_PANEL_UPDATE_SLOTS[1].1,
            single_button_panel_update as *const () as usize as u32,
        ),
        (
            DEMOLITION_PANEL_UPDATE_SLOTS[2].0,
            DEMOLITION_PANEL_UPDATE_SLOTS[2].1,
            house_panel_update as *const () as usize as u32,
        ),
    ]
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

unsafe fn rollback_pointer_patches(installed: &[(u32, [u8; 4])]) {
    for (address, bytes) in installed.iter().rev() {
        if replace_slice_rwx(*address, bytes).is_err() {
            error!("Failed to roll back a building-panel vtable hook at {address:#010x}");
        }
    }
}

type BuildingPanelUpdateFn = unsafe extern "thiscall" fn(*mut u8);

unsafe fn business_panel_owner(panel: *mut u8) -> Option<u8> {
    (!panel.is_null()).then(|| ptr::read_unaligned(panel.add(BUSINESS_PANEL_OWNER)))
}

unsafe fn single_button_panel_owner(panel: *mut u8) -> Option<u8> {
    if panel.is_null() {
        return None;
    }
    let building = ptr::read_unaligned(panel.add(SINGLE_BUTTON_PANEL_BUILDING) as *const *mut u8);
    (!building.is_null()).then(|| ptr::read_unaligned(building.add(2)))
}

unsafe fn house_panel_owner(panel: *mut u8) -> Option<u8> {
    (!panel.is_null()).then(|| ptr::read_unaligned(panel.add(HOUSE_PANEL_OWNER)))
}

unsafe extern "thiscall" fn business_panel_open(panel: *mut u8) {
    call_original_panel_update(panel, DEMOLITION_PANEL_OPEN_SLOTS[0].1);
    if panel_owner_is_foreign(business_panel_owner(panel)) {
        register_demolition_button(panel, BUSINESS_PANEL_DEMOLITION_BUTTON);
    }
}

unsafe extern "thiscall" fn single_button_panel_open(panel: *mut u8) {
    call_original_panel_update(panel, DEMOLITION_PANEL_OPEN_SLOTS[1].1);
    if panel_owner_is_foreign(single_button_panel_owner(panel)) {
        register_demolition_button(panel, SINGLE_BUTTON_PANEL_DEMOLITION_BUTTON);
    }
}

unsafe extern "thiscall" fn house_panel_open(panel: *mut u8) {
    call_original_panel_update(panel, DEMOLITION_PANEL_OPEN_SLOTS[2].1);
    if panel_owner_is_foreign(house_panel_owner(panel)) {
        register_demolition_button(panel, HOUSE_PANEL_DEMOLITION_BUTTON);
    }
}

/// Registers the button with the UI manager exactly as the native open method does
/// for the owner, then shows and enables it.
unsafe fn register_demolition_button(panel: *mut u8, button_offset: usize) {
    let Some(image_base) = active_image_base() else {
        return;
    };
    let get_manager: unsafe extern "thiscall" fn(*mut u8) -> *mut u8 = mem::transmute(image_address(image_base, UI_MANAGER_GET) as usize);
    let register: unsafe extern "thiscall" fn(*mut u8, *mut u8) = mem::transmute(image_address(image_base, UI_MANAGER_REGISTER) as usize);
    let manager = get_manager(image_address(image_base, UI_MANAGER_HOLDER) as *mut u8);
    if manager.is_null() {
        return;
    }
    register(manager, panel.add(button_offset));
    expose_demolition_button(panel, button_offset);
}

unsafe extern "thiscall" fn business_panel_update(panel: *mut u8) {
    call_original_panel_update(panel, DEMOLITION_PANEL_UPDATE_SLOTS[0].1);
    if panel_owner_is_foreign(business_panel_owner(panel)) {
        expose_demolition_button(panel, BUSINESS_PANEL_DEMOLITION_BUTTON);
    }
}

unsafe extern "thiscall" fn single_button_panel_update(panel: *mut u8) {
    call_original_panel_update(panel, DEMOLITION_PANEL_UPDATE_SLOTS[1].1);
    if panel_owner_is_foreign(single_button_panel_owner(panel)) {
        expose_demolition_button(panel, SINGLE_BUTTON_PANEL_DEMOLITION_BUTTON);
    }
}

unsafe extern "thiscall" fn house_panel_update(panel: *mut u8) {
    call_original_panel_update(panel, DEMOLITION_PANEL_UPDATE_SLOTS[2].1);
    if !panel_owner_is_foreign(house_panel_owner(panel)) {
        return;
    }
    for button_offset in HOUSE_PANEL_OTHER_BUTTONS {
        set_button_state(panel, button_offset, false);
    }
    expose_demolition_button(panel, HOUSE_PANEL_DEMOLITION_BUTTON);
}

/// The native executor looks the building up in the command owner's per-town
/// building lists and then in the town's own list. A city-owned building carries
/// an owner outside the player range, which makes the executor return before the
/// lookup. Run it as the current player instead, so the lookup reaches the town's
/// list. The rest of the native removal is unchanged.
unsafe extern "thiscall" fn demolish_foreign_building(command: *mut u8) {
    let Some(image_base) = active_image_base() else {
        return;
    };
    let original: DemolishCommandFn = mem::transmute(image_address(image_base, DEMOLISH_COMMAND_EXECUTE) as usize);
    if command.is_null() {
        original(command);
        return;
    }
    let player_address = command.add(DEMOLISH_COMMAND_PLAYER) as *mut u32;
    let owner = ptr::read_unaligned(player_address);
    let player_count = u32::from(ptr::read_unaligned(image_address(image_base, PLAYER_COUNT) as *const u16));
    let current_player = ptr::read_unaligned(image_address(image_base, CURRENT_PLAYER_ID) as *const u32);
    let executor_player = demolition_executor_player(owner, player_count, current_player);
    let Some(executor_player) = executor_player else {
        original(command);
        return;
    };
    let town_index = ptr::read_unaligned(command.add(DEMOLISH_COMMAND_TOWN) as *const u32);
    let x = ptr::read_unaligned(command.add(DEMOLISH_COMMAND_X) as *const u32);
    let y = ptr::read_unaligned(command.add(DEMOLISH_COMMAND_Y) as *const u32);
    let Some(town) = town_record(image_base, town_index) else {
        original(command);
        return;
    };
    let Some(list_offset) = town_list_containing(image_base, town, x, y) else {
        original(command);
        return;
    };
    debug!("Demolishing a building owned by {owner:#x} from town list {list_offset:#x} as player {executor_player}");
    let searched_head = town.add(TOWN_SEARCHED_BUILDING_LIST) as *mut u16;
    let target_head = town.add(list_offset) as *mut u16;
    let saved_searched_head = ptr::read_unaligned(searched_head);
    if list_offset != TOWN_SEARCHED_BUILDING_LIST {
        ptr::write_unaligned(searched_head, ptr::read_unaligned(target_head));
    }
    ptr::write_unaligned(player_address, executor_player);
    original(command);
    ptr::write_unaligned(player_address, owner);
    if list_offset != TOWN_SEARCHED_BUILDING_LIST {
        // The executor unlinks the building in place; a removed list head lands in the
        // searched slot, so carry it back to the list it belongs to.
        ptr::write_unaligned(target_head, ptr::read_unaligned(searched_head));
        ptr::write_unaligned(searched_head, saved_searched_head);
    }
}

unsafe extern "thiscall" fn draw_building_overlay_if_drawable(view: *mut u8, x: u32, y: u32, alpha: u32) {
    let Some(image_base) = active_image_base() else {
        return;
    };
    if !building_overlay_has_sprite(view, x, y) {
        return;
    }
    let original: unsafe extern "thiscall" fn(*mut u8, u32, u32, u32) = mem::transmute(image_address(image_base, BUILDING_OVERLAY_DRAW) as usize);
    original(view, x, y, alpha);
}

/// Mirrors the lookup in the overlay draw: cell = cells[width * y + x], sprite = sprites[cell & 0xffff].
unsafe fn building_overlay_has_sprite(view: *mut u8, x: u32, y: u32) -> bool {
    if view.is_null() {
        return false;
    }
    let cells = ptr::read_unaligned(view.add(TOWN_VIEW_CELLS) as *const *const u32);
    let sprites = ptr::read_unaligned(view.add(TOWN_VIEW_SPRITES) as *const *const *const u8);
    let row_width = ptr::read_unaligned(view.add(TOWN_VIEW_ROW_WIDTH) as *const u32);
    if cells.is_null() || sprites.is_null() {
        return false;
    }
    let Some(index) = row_width.checked_mul(y).and_then(|row| row.checked_add(x)) else {
        return false;
    };
    let sprite_index = ptr::read_unaligned(cells.add(index as usize)) & 0xffff;
    !ptr::read_unaligned(sprites.add(sprite_index as usize)).is_null()
}

unsafe fn town_record(image_base: u32, town_index: u32) -> Option<*mut u8> {
    let town_count = ptr::read_unaligned(image_address(image_base, TOWN_COUNT) as *const u32);
    let towns = ptr::read_unaligned(image_address(image_base, TOWN_DATA_TABLE) as *const *mut u8);
    (!towns.is_null() && town_index < town_count).then(|| towns.add(town_index as usize * TOWN_RECORD_STRIDE))
}

/// Returns the offset of the town building list whose chain contains a building at x/y.
unsafe fn town_list_containing(image_base: u32, town: *mut u8, x: u32, y: u32) -> Option<usize> {
    let building_at: unsafe extern "thiscall" fn(*mut u8, u32) -> *mut u8 = mem::transmute(image_address(image_base, TOWN_BUILDING_AT) as usize);
    let slot_count = u32::from(ptr::read_unaligned(town.add(TOWN_BUILDING_SLOT_COUNT) as *const u16));
    for list_offset in TOWN_BUILDING_LISTS {
        let mut id = u32::from(ptr::read_unaligned(town.add(list_offset) as *const u16));
        let mut steps = 0;
        while id < slot_count && steps <= slot_count {
            let building = building_at(town, id);
            if building.is_null() {
                break;
            }
            if u32::from(ptr::read(building)) == x && u32::from(ptr::read(building.add(1))) == y {
                return Some(list_offset);
            }
            id = u32::from(ptr::read_unaligned(building.add(4) as *const u16));
            steps += 1;
        }
    }
    None
}

fn demolition_executor_player(owner: u32, player_count: u32, current_player: u32) -> Option<u32> {
    (owner >= player_count && current_player < player_count).then_some(current_player)
}

unsafe fn call_original_panel_update(panel: *mut u8, preferred_address: u32) {
    let Some(image_base) = active_image_base() else {
        return;
    };
    let original: BuildingPanelUpdateFn = mem::transmute(image_address(image_base, preferred_address) as usize);
    original(panel);
}

unsafe fn panel_owner_is_foreign(owner: Option<u8>) -> bool {
    let Some(owner) = owner else {
        return false;
    };
    current_player_byte().is_some_and(|current_player| owner_is_foreign(owner, u32::from(current_player)))
}

unsafe fn current_player_byte() -> Option<u8> {
    let image_base = active_image_base()?;
    let current_player = ptr::read_unaligned(image_address(image_base, CURRENT_PLAYER_ID) as *const u32);
    u8::try_from(current_player).ok()
}

fn owner_is_foreign(owner: u8, current_player: u32) -> bool {
    u32::from(owner) != current_player
}

unsafe fn expose_demolition_button(panel: *mut u8, button_offset: usize) {
    set_button_state(panel, button_offset, true);
}

unsafe fn set_button_state(panel: *mut u8, button_offset: usize, visible: bool) {
    if panel.is_null() {
        return;
    }
    // The game stores each button's dispatch table in this field and passes
    // the field address as `this` when invoking its methods.
    let button_field = panel.add(button_offset);

    let state = i32::from(visible);
    call_button_method(button_field, 0xcc, state);
    call_button_method(button_field, 0x34, state);
}

unsafe fn call_button_method(button_field: *mut u8, method_offset: usize, value: i32) {
    let Some(method_address) = button_method(button_field, method_offset) else {
        return;
    };
    let method: unsafe extern "thiscall" fn(*mut u8, i32) = mem::transmute(method_address);
    method(button_field, value);
}

unsafe fn button_method(button_field: *mut u8, method_offset: usize) -> Option<usize> {
    if button_field.is_null() {
        return None;
    }
    let dispatch_table = ptr::read_unaligned(button_field as *const *const u8);
    if dispatch_table.is_null() {
        return None;
    }
    let method_address = ptr::read_unaligned(dispatch_table.add(method_offset) as *const usize);
    (method_address != 0).then_some(method_address)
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

    static LAST_BUTTON_FIELD: AtomicU32 = AtomicU32::new(0);
    static LAST_BUTTON_STATE: AtomicU32 = AtomicU32::new(u32::MAX);

    unsafe extern "thiscall" fn capture_button_method(button_field: *mut u8, state: i32) {
        LAST_BUTTON_FIELD.store(button_field as u32, Ordering::SeqCst);
        LAST_BUTTON_STATE.store(state as u32, Ordering::SeqCst);
    }

    #[test]
    fn demolition_action_is_enabled_for_city_and_competitor_owners() {
        assert!(owner_is_foreign(0, 1));
        assert!(owner_is_foreign(2, 1));
    }

    #[test]
    fn demolition_action_keeps_the_native_state_for_the_player_owner() {
        assert!(!owner_is_foreign(1, 1));
    }

    #[test]
    fn city_owned_demolition_runs_as_the_current_player() {
        assert_eq!(demolition_executor_player(0xff, 6, 2), Some(2));
        assert_eq!(demolition_executor_player(6, 6, 2), Some(2));
    }

    #[test]
    fn player_and_competitor_demolition_keep_the_native_owner() {
        assert_eq!(demolition_executor_player(2, 6, 2), None);
        assert_eq!(demolition_executor_player(4, 6, 2), None);
        assert_eq!(demolition_executor_player(0xff, 6, 0xff), None);
    }

    #[test]
    fn house_panel_exposes_the_native_demolish_button_not_the_rent_buttons() {
        assert!(!HOUSE_PANEL_OTHER_BUTTONS.contains(&HOUSE_PANEL_DEMOLITION_BUTTON));
    }

    #[test]
    fn button_method_reads_the_dispatch_table_from_its_panel_field() {
        let mut dispatch_table = [0usize; 0xcc / mem::size_of::<usize>() + 1];
        dispatch_table[0xcc / mem::size_of::<usize>()] = capture_button_method as *const () as usize;
        let mut table_pointer = dispatch_table.as_mut_ptr() as *const u8;
        let button_field = (&mut table_pointer as *mut *const u8).cast::<u8>();
        LAST_BUTTON_FIELD.store(0, Ordering::SeqCst);
        LAST_BUTTON_STATE.store(u32::MAX, Ordering::SeqCst);

        unsafe {
            call_button_method(button_field, 0xcc, 1);
        }
        assert_eq!(LAST_BUTTON_FIELD.load(Ordering::SeqCst), button_field as u32);
        assert_eq!(LAST_BUTTON_STATE.load(Ordering::SeqCst), 1);
    }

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
    fn building_overlay_skips_cells_without_a_sprite() {
        let sprite = 0u8;
        let mut sprites = [ptr::null::<u8>(); 0x230];
        sprites[0x22e] = &sprite;
        let row_width = 4u32;
        let mut cells = [0x0700_0000u32; 16];
        cells[(row_width * 2 + 1) as usize] = 0x0000_022e;
        let mut view = vec![0u8; TOWN_VIEW_ROW_WIDTH + 4];
        unsafe {
            ptr::write_unaligned(view.as_mut_ptr().add(TOWN_VIEW_SPRITES) as *mut *const *const u8, sprites.as_ptr());
            ptr::write_unaligned(view.as_mut_ptr().add(TOWN_VIEW_CELLS) as *mut *const u32, cells.as_ptr());
            ptr::write_unaligned(view.as_mut_ptr().add(TOWN_VIEW_ROW_WIDTH) as *mut u32, row_width);

            assert!(building_overlay_has_sprite(view.as_mut_ptr(), 1, 2));
            assert!(!building_overlay_has_sprite(view.as_mut_ptr(), 2, 1));
            assert!(!building_overlay_has_sprite(ptr::null_mut(), 1, 2));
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
