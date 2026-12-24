#!/usr/bin/env python3
import json
import sys
from pathlib import Path

VERSIONS = [
    ("1.20.2", 764), ("1.20.4", 765), ("1.20.6", 766), ("1.21.1", 767),
    ("1.21.3", 768), ("1.21.4", 769), ("1.21.5", 770), ("1.21.6", 771),
    ("1.21.8", 772), ("1.21.9", 773), ("1.21.11", 774),
]

OFFICIAL = [
    ("26.1", "26.1.2", 775), ("26.2", "26.2", 776), ("26.3", "26.3", 777),
    ("26.4", "26.4", 778), ("26.4.1", "26.4.1", 779),
]

CROSS_CHECK = ("26.1", "26.1.2")

MOJANG = {
    "settings": "client_information", "finish_configuration": "finish_configuration",
    "add_resource_pack|resource_pack_send": "resource_pack_push", "resource_pack_receive": "resource_pack",
    "kick_disconnect": "disconnect", "position": "player_position", "update_health": "set_health",
    "update_time": "set_time", "map_chunk": "level_chunk_with_light", "unload_chunk": "forget_level_chunk",
    "block_change": "block_update", "multi_block_change": "section_blocks_update", "spawn_entity": "add_entity",
    "rel_entity_move": "move_entity_pos", "entity_move_look": "move_entity_pos_rot",
    "entity_teleport": "teleport_entity", "sync_entity_position": "entity_position_sync",
    "entity_destroy": "remove_entities", "teleport_confirm": "accept_teleportation", "chat_message": "chat",
    "flying": "move_player_status_only", "block_dig": "player_action", "entity_action": "player_command",
    "arm_animation": "swing|punch", "tick_end": "client_tick_end", "use_entity": "interact",
    "abilities": "player_abilities", "entity_status": "entity_event", "held_item_slot": "set_carried_item",
    "block_place": "use_item_on",
}

MOJANG_PLAY_OUT = {"position": "move_player_pos", "position_look": "move_player_pos_rot", "look": "move_player_rot"}

GROUPS = {"cfg_in": "ConfigIn", "cfg_out": "ConfigOut", "play_in": "PlayIn", "play_out": "PlayOut"}

EXTRA_ATTACKABLE = {"player", "villager", "iron_golem", "snow_golem", "copper_golem"}

PACKETS = {
    ("configuration", "toClient", "cfg_in"): [
        ("cookie_request", "cookie_request"),
        ("disconnect", "disconnect"),
        ("finish", "finish_configuration"),
        ("keep_alive", "keep_alive"),
        ("ping", "ping"),
        ("resource_pack", "add_resource_pack|resource_pack_send"),
        ("known_packs", "select_known_packs"),
        ("code_of_conduct", "code_of_conduct"),
    ],
    ("configuration", "toServer", "cfg_out"): [
        ("client_information", "settings"),
        ("cookie_response", "cookie_response"),
        ("custom_payload", "custom_payload"),
        ("finish", "finish_configuration"),
        ("keep_alive", "keep_alive"),
        ("pong", "pong"),
        ("resource_pack", "resource_pack_receive"),
        ("known_packs", "select_known_packs"),
        ("accept_code_of_conduct", "accept_code_of_conduct"),
    ],
    ("play", "toClient", "play_in"): [
        ("cookie_request", "cookie_request"),
        ("disconnect", "kick_disconnect"),
        ("keep_alive", "keep_alive"),
        ("ping", "ping"),
        ("login", "login"),
        ("respawn", "respawn"),
        ("position", "position"),
        ("health", "update_health"),
        ("time", "update_time"),
        ("resource_pack", "add_resource_pack|resource_pack_send"),
        ("start_configuration", "start_configuration"),
        ("chunk", "map_chunk"),
        ("chunk_batch_finished", "chunk_batch_finished"),
        ("unload_chunk", "unload_chunk"),
        ("block_change", "block_change"),
        ("section_blocks", "multi_block_change"),
        ("spawn_entity", "spawn_entity"),
        ("entity_move", "rel_entity_move"),
        ("entity_move_look", "entity_move_look"),
        ("entity_teleport", "entity_teleport"),
        ("entity_sync", "sync_entity_position"),
        ("entity_destroy", "entity_destroy"),
        ("debug_sample", "debug_sample"),
        ("abilities", "abilities"),
        ("entity_status", "entity_status"),
    ],
    ("play", "toServer", "play_out"): [
        ("confirm_teleport", "teleport_confirm"),
        ("debug_subscribe", "debug_subscription_request|debug_sample_subscription"),
        ("chat_command", "chat_command"),
        ("chat_message", "chat_message"),
        ("chunk_batch_received", "chunk_batch_received"),
        ("client_command", "client_command"),
        ("configuration_acknowledged", "configuration_acknowledged"),
        ("cookie_response", "cookie_response"),
        ("keep_alive", "keep_alive"),
        ("position", "position"),
        ("position_look", "position_look"),
        ("look", "look"),
        ("on_ground", "flying"),
        ("player_action", "block_dig"),
        ("player_command", "entity_action"),
        ("player_input", "player_input"),
        ("player_loaded", "player_loaded"),
        ("pong", "pong"),
        ("resource_pack", "resource_pack_receive"),
        ("swing", "arm_animation"),
        ("tick_end", "tick_end"),
        ("use_entity", "use_entity"),
        ("attack", "attack"),
        ("use_item", "use_item"),
        ("abilities", "abilities"),
        ("held_item", "held_item_slot"),
        ("block_place", "block_place"),
    ],
}

HAZARDS = {
    "water", "lava", "fire", "soul_fire", "cactus", "sweet_berry_bush", "powder_snow",
    "magma_block", "campfire", "soul_campfire", "cobweb", "wither_rose", "nether_portal",
    "end_portal", "bubble_column", "pointed_dripstone", "icicle", "brittle_ice",
}

LIQUIDS = {"water", "bubble_column", "kelp", "kelp_plant", "seagrass", "tall_seagrass"}

ATTACKABLE = {"hostile", "animal", "mob", "water_creature", "passive", "ambient", "player"}


def load(path):
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)


def packet_ids(protocol, state, direction, names):
    mappings = protocol[state][direction]["types"]["packet"][1][0]["type"][1]["mappings"]
    by_name = {name: int(key, 16) for key, name in mappings.items()}
    result = []
    for field, aliases in names:
        value = -1
        for alias in aliases.split("|"):
            if alias in by_name:
                value = by_name[alias]
                break
        result.append((field, value))
    return result


def flags(name):
    value = 0x80 if name in HAZARDS or name in LIQUIDS else 0
    return value | (0x40 if name in LIQUIDS else 0)


def block_ranges(blocks, shapes):
    states = {}
    for block in blocks:
        name = block["name"]
        reference = shapes["blocks"][name]
        for offset, state in enumerate(range(block["minStateId"], block["maxStateId"] + 1)):
            shape_id = reference[offset] if isinstance(reference, list) else reference
            boxes = shapes["shapes"][str(shape_id)]
            height = max((box[4] for box in boxes), default=0.0)
            value = min(63, round(height * 16))
            states[state] = value | flags(name)
    return merge_states(states)


def merge_states(states):
    ranges = []
    for state in sorted(states):
        value = states[state]
        if value == 0:
            continue
        if ranges and ranges[-1][1] == state - 1 and ranges[-1][2] == value:
            ranges[-1][1] = state
        else:
            ranges.append([state, state, value])
    return ranges


def id_ranges(values):
    ranges = []
    for value in sorted(values):
        if ranges and ranges[-1][1] == value - 1:
            ranges[-1][1] = value
        else:
            ranges.append([value, value])
    return ranges


def official_ids(report, state, direction, group, names):
    packets = report[state]["clientbound" if direction == "toClient" else "serverbound"]
    result = []
    for field, aliases in names:
        mojang = MOJANG_PLAY_OUT.get(aliases) if group == "play_out" else None
        mojang = mojang or MOJANG.get(aliases, aliases)
        value = -1
        for alias in mojang.split("|"):
            entry = packets.get(f"minecraft:{alias}")
            if entry is not None:
                value = entry["protocol_id"]
                break
        result.append((field, value))
    return result


def official_dump(path, expected_protocol):
    states, attackable = {}, []
    for line in path.read_text(encoding="utf-8").splitlines():
        kind, *parts = line.split()
        if kind == "protocol" and int(parts[0]) != expected_protocol:
            sys.exit(f"{path}: protocol {parts[0]}, expected {expected_protocol}")
        if kind == "block":
            value = min(63, round(float(parts[2]) * 16))
            states[int(parts[0])] = value | flags(parts[1])
        if kind == "entity" and (parts[2] != "misc" or parts[1] in EXTRA_ATTACKABLE):
            attackable.append(int(parts[0]))
    return merge_states(states), id_ranges(attackable)


def main():
    if len(sys.argv) != 3:
        sys.exit("usage: tools/generate.py <minecraft-data/data directory> <tools/official.py output>")
    base, official = Path(sys.argv[1]), Path(sys.argv[2])
    paths = load(base / "dataPaths.json")["pc"]
    block_tables, entity_tables, rows = {}, {}, []

    def add(name, number, groups, blocks, attackable):
        block_key = tuple(tuple(r) for r in blocks)
        entity_key = tuple(tuple(r) for r in attackable)
        block_tables.setdefault(block_key, f"BLOCKS_{number}")
        entity_tables.setdefault(entity_key, f"ATTACKABLE_{number}")
        row = [f'    ProtocolSpec {{ name: "{name}", protocol: {number},']
        for group, ids in groups.items():
            body = ", ".join(f"{field}: {value}" for field, value in ids)
            row.append(f"        {group}: {GROUPS[group]} {{ {body} }},")
        row.append(f"        blocks: {block_tables[block_key]}, attackable: {entity_tables[entity_key]} }},")
        rows.append("\n".join(row))

    for name, number in VERSIONS:
        entry = paths[name]
        protocol = load(base / entry["protocol"] / "protocol.json")
        groups = {group: packet_ids(protocol, state, direction, names)
                  for (state, direction, group), names in PACKETS.items()}
        blocks = block_ranges(load(base / entry["blocks"] / "blocks.json"),
                              load(base / entry["blockCollisionShapes"] / "blockCollisionShapes.json"))
        entities = load(base / entry["entities"] / "entities.json")
        add(name, number, groups, blocks,
            id_ranges(e["id"] for e in entities if e.get("type") in ATTACKABLE))

    data_name, official_name = CROSS_CHECK
    reference = load(base / paths[data_name]["protocol"] / "protocol.json")
    report = load(official / official_name / "packets.json")
    for (state, direction, group), names in PACKETS.items():
        expected = packet_ids(reference, state, direction, names)
        actual = official_ids(report, state, direction, group, names)
        if expected != actual:
            differences = [(a, b) for a, b in zip(expected, actual) if a != b]
            sys.exit(f"name mapping mismatch in {group}: {differences}")

    for name, folder, number in OFFICIAL:
        report = load(official / folder / "packets.json")
        groups = {group: official_ids(report, state, direction, group, names)
                  for (state, direction, group), names in PACKETS.items()}
        blocks, attackable = official_dump(official / folder / "dump.txt", number)
        add(name, number, groups, blocks, attackable)

    out = ["use super::ProtocolSpec;", ""]
    tables = []
    for (_, _, group), names in PACKETS.items():
        fields = "\n".join(f"    pub {field}: i32," for field, _ in names)
        tables.append(f"pub struct {GROUPS[group]} {{\n{fields}\n}}")
    out.append("\n\n".join(tables))
    out.append("")
    for key, name in block_tables.items():
        body = ",".join(f"({a},{b},{c})" for a, b, c in key)
        out.append(f"#[rustfmt::skip]\nstatic {name}: &[(u16, u16, u8)] = &[{body}];")
    for key, name in entity_tables.items():
        body = ",".join(f"({a},{b})" for a, b in key)
        out.append(f"#[rustfmt::skip]\nstatic {name}: &[(i32, i32)] = &[{body}];")
    out.append("")
    out.append("#[rustfmt::skip]\npub static SPECS: &[ProtocolSpec] = &[\n" + "\n".join(rows) + "\n];")
    target = Path(__file__).resolve().parent.parent / "src" / "versions" / "tables.rs"
    target.write_text("\n".join(out) + "\n", encoding="utf-8")
    print(f"wrote {target}")


if __name__ == "__main__":
    main()
