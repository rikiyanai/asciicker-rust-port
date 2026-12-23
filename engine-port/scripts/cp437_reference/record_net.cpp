// Records the network layer of the C++ CP437 runtime: the layout of every message with one filled
// sample each, how input is quantised, and how received positions are smoothed.
// Run by record_net.sh, once for the runtime at the root of the repository and once for numabe.
//
// Usage: record_net OUTPUT_DIR

#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <string>

#include "game.h"
#include "actor_visual_profile_table.generated.h"
#include "physics_tick.h"
#include "server/multiplayer_protocol.h"
#include "server/mp_move.h"
#include "server/mp_step.h"
#include "snapshot_client/local_snapshot_presentation_track.h"
#include "snapshot_client/remote_snapshot_presentation_track.h"
#include "snapshot_client/snapshot_entity_decoder.h"

// ---- What mp_move.cpp refers to in functions that are not used here ----

void GetPhysicsPos(Physics*, float*) { abort(); }
void SavePhysicsState(Physics*, PhysicsFullState*) { abort(); }
void RestorePhysicsState(Physics*, const PhysicsFullState*) { abort(); }
MpStepState MpStepFromPhysicsState(const PhysicsFullState*, const float*) { abort(); }
MpStepState MpStepOnce(const MpStepState&, const MpStepInput&, const MpStepEnv&, MpStepResult*) { abort(); }
MpStepEnv MpStepBuildEnv(Terrain*, World*, const ServerWorldEntityRegistry*, uint64_t, float, uint8_t) { abort(); }
bool Server::Send(const uint8_t*, int) { abort(); }

// ---- Layouts and samples ----

static FILE* layout;
static FILE* samples;

// Every sample byte pattern is distinct: field number n of a struct gets a value made from n.
static int field_number;

template <typename T> static void fill(T& field) { field = (T)(100 * ++field_number + 23); }
template <> void fill(uint8_t& field) { field = (uint8_t)(++field_number); }
template <> void fill(int8_t& field) { field = (int8_t)(-++field_number); }
template <> void fill(int16_t& field) { field = (int16_t)(-100 * ++field_number - 23); }
template <> void fill(float& field) { field = -0.25f + 10.0f * (float)++field_number; }
template <> void fill(double& field) { field = -0.125 + 10.0 * (double)++field_number; }
template <typename T, size_t N> static void fill(T (&fields)[N]) { for (T& field : fields) fill(field); }

static void begin(const char* name, size_t size)
{
	fprintf(layout, "%s %u\n", name, (unsigned)size);
	field_number = 0;
}

static void end(const char* name, const void* message, size_t size)
{
	fprintf(samples, "%s ", name);
	for (size_t i = 0; i < size; i++)
		fprintf(samples, "%02x", ((const uint8_t*)message)[i]);
	fprintf(samples, "\n");
}

#define BEGIN(type) { type message = {}; const char* name = #type; begin(name, sizeof(type));
#define WHERE(field) fprintf(layout, "  %s %u %u\n", #field, \
	(unsigned)((const char*)&message.field - (const char*)&message), (unsigned)sizeof(message.field))
#define TOKEN(letter) WHERE(token); message.token = letter
#define F(field) WHERE(field); fill(message.field)
#define ZERO(field) WHERE(field)
#define TEXT(field, text) WHERE(field); snprintf(message.field, sizeof(message.field), "%s", text)
#define END end(name, &message, sizeof(message)); }

#define CONTRACT_HASHES \
	TEXT(bundle_hash, ACTOR_VISUAL_PROFILE_COMPILED_TABLE_SHA256); \
	TEXT(ids_lock_hash, ACTOR_VISUAL_PROFILE_IDS_SHA256); \
	TEXT(glyph_manifest_hash, ACTOR_VISUAL_PROFILE_GLYPH_MANIFEST_SHA256); \
	TEXT(content_pack_id, ACTOR_VISUAL_PROFILE_CONTENT_PACK_ID)
#define ATLAS_HASHES \
	TEXT(lut_hash, ACTOR_VISUAL_PROFILE_LUT_SHA256); \
	TEXT(page_atlas_chain_hash, ACTOR_VISUAL_PROFILE_PAGE_ATLAS_CHAIN_SHA256)

static void record_messages()
{
	BEGIN(STRUCT_REQ_JOIN_V2)
		TOKEN('G');
		WHERE(appearance_contract_version);
		message.appearance_contract_version = (uint16_t)kCompiledActorVisualTableHeader.compiled_schema_version;
		CONTRACT_HASHES; TEXT(name, "Ann O'Nym"); ATLAS_HASHES; TEXT(requested_skin, "witch");
	END
	BEGIN(STRUCT_REQ_SKIN_CYCLE) TOKEN('S'); ZERO(pad); END
	BEGIN(STRUCT_REQ_INPUT_MOVE)
		TOKEN('M'); F(move_x); F(move_y); F(move_z); F(flags); F(yaw100); F(input_seq);
	END
	BEGIN(STRUCT_REQ_ITEM_ACTION) TOKEN('I'); F(kind); F(item_id); F(pos); END
	BEGIN(STRUCT_REQ_SNAPSHOT_ACK) TOKEN('A'); ZERO(pad); F(seq); END
	BEGIN(STRUCT_REQ_SWING) TOKEN('H'); ZERO(pad); F(target_id); END
	BEGIN(STRUCT_REQ_RESPAWN) TOKEN('R'); ZERO(pad); ZERO(pad2); F(pos); END
	BEGIN(STRUCT_REQ_LAG) TOKEN('L'); F(stamp); F(trace_seq); F(client_send_us32); END

	BEGIN(STRUCT_RSP_JOIN)
		TOKEN('n'); F(maxcli); F(id); F(world_seed);
		WHERE(appearance_contract_version);
		message.appearance_contract_version = (uint16_t)kCompiledActorVisualTableHeader.compiled_schema_version;
		CONTRACT_HASHES; ATLAS_HASHES;
#ifdef NUMABE
		WHERE(curvature_present); message.curvature_present = 1;
		F(curvature_kind); F(curvature_kappa); F(curvature_anchor);
#endif
	END
	BEGIN(STRUCT_BRC_JOIN_REJECT_V2) TOKEN('g'); F(reason_code); F(appearance_contract_version); END
	BEGIN(STRUCT_BRC_JOIN)
		TOKEN('j'); F(life_state); F(mount_state); F(locomotion_state); F(combat_state); F(pos); F(dir);
		F(id); F(presentation_kind_id); F(presentation_started_tick); TEXT(name, "Ann O'Nym");
	END
	BEGIN(STRUCT_BRC_EXIT) TOKEN('e'); ZERO(pad); F(id); END
	BEGIN(STRUCT_BRC_APPEARANCE_STATE_V2)
		TOKEN('a'); F(entity_type); F(entity_id); F(loadout_revision); F(appearance_contract_version);
		F(appearance_profile_id); F(skin_definition_id); F(mount_definition_id); F(variation_id); F(rig_id);
		F(source_kind); F(projection_kind); F(subject_kind);
		WHERE(entry_count); message.entry_count = 3;
		TEXT(subject_key, "adventurer");
		WHERE(entries);
		for (int i = 0; i < 3; i++)
		{
			fill(message.entries[i].slot_kind_id);
			fill(message.entries[i].item_definition_id);
			fill(message.entries[i].visual_style_id);
			fill(message.entries[i].state_flags);
		}
	END
	BEGIN(STRUCT_BRC_ITEM_CHANGE_V2)
		TOKEN('i'); F(kind); F(item_id); F(owner_id); F(item_definition_id); F(visual_style_id);
		F(equip_slot_kind_id); F(state_flags); F(event_id); F(tick); F(pos);
	END
	BEGIN(STRUCT_BRC_DECAL_ADD) TOKEN('v'); F(matid); ZERO(pad); F(event_id); F(tick); F(x); F(y); F(r); END
	BEGIN(STRUCT_BRC_SWING)
		TOKEN('h'); F(attacker_id); F(target_id); F(weapon_item_id); F(pos); F(dir); F(target_pos);
	END
	BEGIN(STRUCT_BRC_DAMAGE) TOKEN('d'); F(damage); F(target_id); F(attacker_id); F(new_hp); END
	BEGIN(STRUCT_BRC_DEATH) TOKEN('k'); ZERO(pad); F(dead_id); F(killer_id); END
	BEGIN(STRUCT_BRC_RESPAWN) TOKEN('r'); ZERO(pad); F(player_id); F(pos); END
	BEGIN(STRUCT_RSP_LAG)
		TOKEN('l'); F(stamp); F(trace_seq); F(client_send_us32); F(server_rx_us32); F(server_enqueue_us32);
		F(server_flush_start_us32); F(server_flush_finish_us32); F(server_rx_epoch_us); F(server_enqueue_epoch_us);
		F(server_flush_start_epoch_us); F(server_flush_finish_epoch_us); F(prev_flush_trace_seq);
		F(prev_server_flush_finish_us32); F(prev_server_flush_finish_epoch_us);
	END
	BEGIN(STRUCT_BRC_COLLISION_DEBUG)
		TOKEN('c');
		WHERE(count); message.count = 2;
		F(total_count); F(player_id); F(tick); F(chunk_index); F(chunk_count); F(support_source); F(push_source);
		F(support_item_id); F(player_pos); F(support_z);
		WHERE(samples);
		for (int i = 0; i < 2; i++)
		{
			STRUCT_BRC_COLLISION_DEBUG_SAMPLE& sample = message.samples[i];
			fill(sample.source); fill(sample.flags); fill(sample.item_id); fill(sample.entity_id);
			fill(sample.inst_id); fill(sample.mesh_id); fill(sample.face_ordinal);
			fill(sample.bmin); fill(sample.bmax); fill(sample.normal);
		}
	END

	// Chat is sent up to the end of its text; the client adds the size of the longer 't' header.
	{
		const char* text = "Hello there";
		STRUCT_REQ_TALK request = {};
		request.token = 'T';
		request.len = (uint8_t)strlen(text);
		memcpy(request.str, text, strlen(text));
		end("STRUCT_REQ_TALK", &request, 4 + request.len);
		STRUCT_BRC_TALK broadcast = {};
		broadcast.token = 't';
		broadcast.len = (uint8_t)strlen(text);
		broadcast.id = 123;
		memcpy(broadcast.str, text, strlen(text));
		end("STRUCT_BRC_TALK", &broadcast, 4 + broadcast.len);
	}

	// A snapshot of two entities, built as SvrBuildSnapshots does.
	std::string snapshot;
	BEGIN(STRUCT_SNAPSHOT_BASELINE)
		TOKEN('b'); WHERE(layout_version); F(seq); F(tick); WHERE(entity_count); WHERE(entity_size);
		message.entity_count = 2;
#ifdef NUMABE
		message.layout_version = SNAPSHOT_LAYOUT_VERSION_S3_POSE_FRAME;
		message.entity_size = sizeof(STRUCT_SNAPSHOT_ENTITY) + sizeof(STRUCT_SNAPSHOT_ENTITY_S3_POSE);
#else
		message.layout_version = 10;
		message.entity_size = sizeof(STRUCT_SNAPSHOT_ENTITY);
#endif
		snapshot.assign((const char*)&message, sizeof(message));
	}
	for (int i = 0; i < 2; i++)
	{
		FILE* described = layout;
		if (i == 1)
			layout = fopen("/dev/null", "w");
		if (!layout && !(layout = fopen("NUL", "w")))
			exit(1);
		BEGIN(STRUCT_SNAPSHOT_ENTITY)
			field_number = i * 50;
			F(entity_id); F(entity_type); F(life_state); F(mount_state); F(locomotion_state); F(combat_state);
			F(presentation_kind_id); F(state_flags); F(pos); F(dir); F(hp); F(max_hp); F(last_authoritative_tick);
			F(presentation_started_tick); F(applied_input_seq); F(vel); F(yaw); F(yaw_vel); F(slope);
			F(accum_contact); F(knockback); F(terrain_z); F(support_z); F(support_item_id); F(support_source);
			WHERE(support_valid); message.support_valid = 1;
			snapshot.append((const char*)&message, sizeof(message));
			(void)name;
		}
#ifdef NUMABE
		BEGIN(STRUCT_SNAPSHOT_ENTITY_S3_POSE)
			WHERE(s3_valid); ZERO(reserved);
			field_number = 40;
			// The second entity has no pose.
			if (i == 0) { message.s3_valid = 1; }
			F(s3_ground); F(s3_east);
			if (i == 1) message = {};
			snapshot.append((const char*)&message, sizeof(message));
			(void)name;
		}
#endif
		if (i == 1)
			fclose(layout);
		layout = described;
	}
	end("SNAPSHOT", snapshot.data(), snapshot.size());
}

// ---- Input ----

static void record_input(FILE* out)
{
	const float inf = std::numeric_limits<float>::infinity();
	const float nan = std::numeric_limits<float>::quiet_NaN();
	for (float value : { inf, -inf, nan, -2.0f, 2.0f })
		fprintf(out, "force %08x %d\n", *(uint32_t*)&value, MpMoveQuantizeMove(value));
	for (int i = -1050; i <= 1050; i++)
	{
		float value = (float)i / 1000.0f;
		fprintf(out, "force %08x %d\n", *(uint32_t*)&value, MpMoveQuantizeMove(value));
	}
	for (float value : { inf, -inf, nan })
		fprintf(out, "yaw %08x %d\n", *(uint32_t*)&value, MpMoveQuantizeYaw100(value));
	for (int i = -2000; i <= 2000; i++)
	{
		float value = (float)i * 0.4567f;
		fprintf(out, "yaw %08x %d\n", *(uint32_t*)&value, MpMoveQuantizeYaw100(value));
	}
	for (int jump = 0; jump < 2; jump++)
		for (int fly = 0; fly < 2; fly++)
			for (int attack = 0; attack < 2; attack++)
				for (int mount = 0; mount < 4; mount++)
					fprintf(out, "flags %d %d %d %d %d\n", jump, fly, attack, mount,
						MpMovePackFlags(jump, fly, attack, (uint8_t)mount));
}

// ---- Smoothing ----

struct Lcg
{
	uint32_t state;
	float unit() { state = state * 1664525u + 1013904223u; return (float)(state >> 8) / 16777216.0f; }
};

static void put(FILE* out, float value) { fprintf(out, " %08x", *(uint32_t*)&value); }

// Two streams through one script: "snapshot" lines are what arrives, "remote" and "local" lines are
// what a frame shows. Times are in microseconds; numbers are the bits of a float.
static void record_smoothing(FILE* out)
{
	static Human remote;
	static LocalSnapshotPresentationTrack local;
	ResetLocalSnapshotPresentationTrack(&local);
	Lcg random = { 4711 };
	float pos[3] = { 100, -50, 300 };
	float dir = 170;
	uint8_t life = LIFE_STATE::ALIVE;
	uint32_t tick = 1000;
	uint64_t now = 5000000;
	uint64_t next_snapshot = now;

	for (int frame = 0; frame < 1500; frame++)
	{
		now += 4000 + (uint64_t)(random.unit() * 24000.0f);
		if (frame == 700)
		{
			// Everything stalls.
			now += 400000;
			next_snapshot += 400000;
			tick += 12;
		}
		while (next_snapshot <= now)
		{
			// Mostly every tick; sometimes a gap, a long gap, a jump, a death and a revival.
			// The port weighs heights differently, so they stay the same here.
			for (int i = 0; i < 2; i++)
				pos[i] += (random.unit() - 0.4f) * 2.0f;
			dir = MpWrapYaw(dir + (random.unit() - 0.3f) * 30.0f);
			if (tick % 211 == 0)
				pos[0] += 60;
			if (tick % 307 == 0)
				pos[1] -= 20;
			if (tick % 401 == 0)
				life = LIFE_STATE::DEAD;
			if (tick % 401 == 90)
				life = LIFE_STATE::ALIVE;
			STRUCT_SNAPSHOT_ENTITY entity = {};
			entity.life_state = life;
			uint64_t arrival = now;
			AcceptRemoteActorPresentationSnapshot(&remote, &entity, pos, dir, tick, arrival);
			fprintf(out, "snapshot %llu %u %u", (unsigned long long)arrival, tick, (unsigned)life);
			for (float value : { pos[0], pos[1], pos[2], dir })
				put(out, value);
			fprintf(out, "\n");
			uint32_t ticks = random.unit() < 0.05f ? 3 : 1;
			if (frame == 900 || frame == 901)
				ticks = 12;
			tick += ticks;
			next_snapshot += 33333 * ticks;
		}
		float shown[3] = { remote.pos[0], remote.pos[1], remote.pos[2] };
		float shown_dir = remote.dir;
		if (!SampleRemoteActorInterpolation(&remote.remote_presentation_track, now,
				GetRemoteActorInterpolationDelayUs(), shown, &shown_dir, 0, 0, 0))
		{
			memcpy(shown, remote.pos, sizeof(shown));
			shown_dir = remote.dir;
		}
		fprintf(out, "remote %llu", (unsigned long long)now);
		for (float value : { shown[0], shown[1], shown[2], shown_dir })
			put(out, value);
		SampleLocalSnapshotPresentationTrack(&local, true, now, pos, dir, pos, dir, life, shown, &shown_dir);
		fprintf(out, "\nlocal %llu", (unsigned long long)now);
		for (float value : { shown[0], shown[1], shown[2], shown_dir })
			put(out, value);
		fprintf(out, "\n");
	}
}

static FILE* create(const std::string& path)
{
	FILE* file = fopen(path.c_str(), "wb");
	if (!file)
	{
		fprintf(stderr, "cannot write %s\n", path.c_str());
		exit(1);
	}
	return file;
}

int main(int argc, char** argv)
{
	if (argc != 2)
		return 1;
	std::string directory = argv[1];
	layout = create(directory + "/layout.txt");
	samples = create(directory + "/samples.txt");
	record_messages();
	fclose(layout);
	fclose(samples);
	FILE* input = create(directory + "/input.txt");
	record_input(input);
	fclose(input);
	FILE* smoothing = create(directory + "/smoothing.txt");
	record_smoothing(smoothing);
	fclose(smoothing);
	return 0;
}
