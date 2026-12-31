// Read actual CP437 server catalog/selection helpers, without a renderer build.
#include <cstring>
#include <cstdio>
#include <iostream>
#include <iomanip>
#include <vector>
#include <string>
#include <cctype>
#include "actor_visual_catalog_source.h"
#include "appearance_skin_selection.h"
int main(){
 std::vector<std::string> names={"","default","gromit","nobody"};
 for(const auto&s:kAppearanceSelectableSkins){names.emplace_back(s.alias);std::string upper=s.alias;for(char&c:upper)c=(char)toupper((unsigned char)c);names.push_back(upper);}
 auto&out=std::cout;out<<std::setprecision(9);
 out<<"# Actual C++ server catalog and selection; regenerate with record_catalog.py\n";
 out<<"counts "<<kAppearanceCatalogItemCount<<' '<<kAppearanceCatalogMountCount<<' '<<kAppearanceCatalogProfileCount<<' '<<names.size()<<'\n';
 for(const auto&i:kAppearanceCatalogItems){
  if(i.explicit_pickup_only!=i.placeable || strcmp(i.world_sprite_path,i.inventory_sprite_path) || i.spawns_projectile_on_swing!=(i.projectile_units_per_tick>0))return 2;
  out<<"item "<<i.id<<' '<<i.slot_kind_id<<' '<<i.mount_definition_id<<' '<<i.swing_presentation_kind_id<<' '<<(int)i.gameplay_kind<<' '<<(int)i.swing_presentation_ticks<<' '<<i.swing_range_units<<' '<<i.projectile_units_per_tick<<' '<<(int)i.placeable<<' '<<(int)i.block_break_power<<' '<<i.placed_durability<<' '<<i.place_distance_units<<' '<<i.collision_radius_units<<' '<<i.collision_height_units<<' '<<i.slug<<' '<<i.world_sprite_path<<' '<<(i.world_mesh_path?i.world_mesh_path:"-")<<'\n';
 }
 for(const auto&m:kAppearanceCatalogMounts)out<<"mount "<<m.id<<' '<<(int)m.runtime_mount_state<<' '<<m.rig_id<<'\n';
 for(const auto&p:kAppearanceCatalogProfiles)out<<"profile "<<p.id<<' '<<p.skin_definition_id<<' '<<p.slug<<' '<<(int)AppearanceCatalogProfileAllowsEquipment(p.id)<<' '<<kAppearanceSelectableSkins[NextAppearanceSelectableSkinIndex(p.id)].alias<<'\n';
 for(const auto&name:names){char field[APPEARANCE_REQUESTED_SKIN_CAP]={};strcpy(field,name.c_str());int skin=ResolveAppearanceSkinRequest(field,sizeof field,nullptr);out<<"skin "<<(name.empty()?"-":name)<<' '<<kAppearanceSelectableSkins[skin].appearance_profile_id<<'\n';}
}
