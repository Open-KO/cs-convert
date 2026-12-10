//! Names and reference targets from 51g §2, in stock column order.

use crate::plugin::FormatResult;

pub(super) struct Spec {
    pub(super) name: &'static str,
    source: &'static str,
    fields: &'static str,
    pub(super) unused: bool,
}

pub(super) struct Column {
    pub(super) name: String,
    pub(super) reference: Option<&'static str>,
    pub(super) item: bool,
    pub(super) unused: bool,
}

impl Spec {
    pub(super) fn path(&self, ext: u8) -> String {
        if self.name == super::EXTENSIONS {
            format!("data/item_ext_{ext}_us.tbl")
        } else {
            format!("data/{}.tbl", self.source)
        }
    }

    pub(super) fn column_count(&self) -> usize {
        self.fields.split_whitespace().count()
    }

    pub(super) fn columns(&self) -> FormatResult<Vec<Column>> {
        self.fields
            .split_whitespace()
            .map(|field| {
                let unused = field.starts_with('!');
                let field = field.trim_start_matches('!');
                let (name, reference) = field
                    .split_once('@')
                    .map_or((field, None), |(name, target)| (name, Some(target)));
                if name.is_empty() {
                    return Err("empty stock column name".into());
                }
                Ok(Column {
                    name: name.to_owned(),
                    reference,
                    item: reference == Some("item_org") && name != "owning_base_item",
                    unused,
                })
            })
            .collect()
    }
}

macro_rules! tables {
    ($($name:literal: $source:literal => $fields:expr $(, $unused:literal)?;)+) => {
        &[$(Spec { name: $name, source: $source, fields: $fields, unused: false $(|| $unused)? }),+]
    };
}

const LOOKS: &str = "
    looks_id !label skeleton animation upper lower face hands feet hair extra1 extra2 extra3 extra4
    collision_skin character effect_attachment joint_flag joint_right joint_left joint_left_shield !unused_22
    footstep@sound attack_sound@sound !attack_sound_2@sound struck_sound@sound !struck_sound_2@sound
    death_sound_a@sound death_sound_b@sound breathing_sound@sound !breathing_sound_2@sound !unused_32
    behaviour death_effect@fx turns name_always opacity opacity_2";

pub(super) const TABLES: &[Spec] = tables! {
    "texts": "texts_us" => "text_id text";
    "zones": "zones" => "full_zone_id terrain check_name colour_map light_map objects extended_collision minimap sky show_enemy fixed_hour point_lights event_cells npc_collision sound_areas view_distance flag el_morad_battle_music@sound !el_morad_town_music@sound karus_battle_music@sound town_music@sound sub_effects name_rule event_areas monster_preload";
    "uis": "uis_us" => UI_COLUMNS;
    "upc_defaultlooks": "upc_defaultlooks" => LOOKS;
    "item_org": "item_org_us" => "
        base_item_number extension_table display_name description !unused shop_filter model_resource icon_resource
        attack_sound@sound struck_sound@sound item_kind robe wear_position race class damage attack_interval reach weight
        durability price sale_kind armour_class stacking use_skill@skill_magic_main element_effect level_min level_max
        rank title required_strength required_stamina required_dexterity required_intelligence required_magic_power
        shop_group grade national_point_price fixed_shop_slot";
    "item_ext": "" => "
        extension_id variant_name owning_base_item@item_org !designer_note weapon_effect@fx model_resource icon_resource
        variant_kind damage attack_interval_percent hit_rate evasion_rate durability price_multiplier armour_class
        dagger_defence sword_defence club_defence axe_defence spear_defence arrow_defence fire_damage ice_damage
        lightning_damage poison_damage health_drain mana_damage mana_drain physical_repel grade_addend bonus_strength
        bonus_stamina bonus_dexterity bonus_intelligence bonus_magic_power bonus_health bonus_mana fire_resistance
        ice_resistance lightning_resistance magic_resistance poison_resistance curse_resistance skill_or_grade !unused
        level rank title required_strength required_stamina required_dexterity required_intelligence required_magic_power";
    "quest_menu": "quest_menu_us" => "menu_id caption";
    "quest_talk": "quest_talk_us" => "talk_id text portrait@connect_image sound@sound";
    "quest_content": "quest_content_us" => "id level class_group quest_name summary text", true;
    "npc_shout": "npc_shout_us" => "npc_type text";
    "quest_guide": "quest_guide_us" => "guide_id level_min level_max title description viewer_text";
    "disguisering": "disguisering_us" => "id form_name level_min transformation_skill@skill_magic_main opening_item@item_org availability note";
    "cloak": "cloak" => "id !name gold_price required_item@item_org clan_grade clan_points cloak_class";
    "npc_looks": "npc_looks" => LOOKS;
    "skill_magic_main": "skill_magic_main_us" => "
        skill_id !native_name display_name description cast_animation requirement !unused cast_effect@fx cast_joints
        release_effect@fx release_joint projectile_effect@fx target_effect@fx target_joint target_kind required_level
        class_page mana_cost health_cost weapon_family consumed_item@item_org cast_time cooldown !remaining_cooldown
        !remaining_cast_time interrupt_survival first_detail_type second_detail_type range learn_quest pet_auto_use
        skill_level icon_number";
    "exchange_quest": "exchange_quest" => "
        id npc description input_item_1 input_item_2 input_item_3 input_item_4 gold level class rank spare_1 spare_2
        success_percent result_item_1 result_item_2 result_item_3 result_item_4 result_item_5 result_item_6", true;
    "fx": "fx" => "effect_id !description bundle sound@sound !area_effect";
    "ui_help": "ui_help_us" => "id title text";
    "web_address": "web_address_us" => "page_id address form_part_1 form_kind_1 form_part_2 form_kind_2 form_part_3 form_kind_3 form_part_4 form_kind_4";
    "piece_exchange": "piece_exchange_us" => "id count_or_item";
    "quest_helper": "quest_helper_us" => "
        row_id message_type required_level required_experience class_group nation list_flag zone npc_id@npc quest_number
        state !unused_12 !unused_13 item_exchange@item_exchange talk_text@quest_talk !server_script
        quest_guide@quest_guide location@quest_npc_desc";
    "item_exchange": "item_exchange_us" => "
        id exchange_type required_item_1@item_org required_count_1 required_item_2@item_org required_count_2
        required_item_3@item_org required_count_3 required_item_4@item_org required_count_4
        required_item_5@item_org required_count_5 reward_item_1@item_org reward_count_1 reward_item_2@item_org
        reward_count_2 reward_item_3@item_org reward_count_3 reward_item_4@item_org reward_count_4
        reward_item_5@item_org reward_count_5 item_source_1@quest_item_desc item_source_2@quest_item_desc
        item_source_3@quest_item_desc item_source_4@quest_item_desc";
    "connect_image": "connect_image_us" => "portrait_id first_picture@quest_image second_picture@quest_image";
    "quest_image": "quest_image_us" => "picture_id picture";
    "seed_msg": "seed_msg_us" => "
        message_id speaker nation zone pet_level_min pet_level_max player_level_min player_level_max
        experience_threshold hour_min hour_max weekday emoticon karus_portrait@connect_image el_morad_portrait@connect_image
        text text_colour answer_1 next_message_1@seed_msg answer_2 next_message_2@seed_msg seconds sound@sound
        priority event_value event_type pet_animation";
    "quest_item_desc": "quest_item_desc_us" => "id !item@item_org karus_location@quest_npc_desc el_morad_location@quest_npc_desc";
    "quest_npc_desc": "quest_npc_desc_us" => "
        location_id prototype_id map_point !nation zone kind name description portrait@quest_image place_caption
        karus_x karus_z el_morad_x el_morad_z";
    "help_large_class": "help_large_class_us" => "id caption page";
    "help_medium_class": "help_medium_class_us" => "id large_entry@help_large_class caption";
    "help_small_class": "help_small_class_us" => "id medium_entry@help_medium_class title text";
    "faq": "faq_us" => "id question answer";
    "chat_seedmsg": "chat_seedmsg_us" => "id keyword keyword_group percent_chance";
    "quest_monster_exchange": "quest_monster_exchange_us" => "
        kill_group_id monster_1_1 !monster_1_2 !monster_1_3 !monster_1_4 kills_1
        monster_2_1 !monster_2_2 !monster_2_3 !monster_2_4 kills_2
        monster_3_1 !monster_3_2 !monster_3_3 !monster_3_4 kills_3
        monster_4_1 !monster_4_2 !monster_4_3 !monster_4_4 kills_4";
    "player_experience": "player_experience" => "level required_experience";
    "mob": "mob_us" => "prototype_id display_name looks@npc_looks unique_flag";
    "npc": "npc_us" => "prototype_id display_name looks@npc_looks !voice_1@sound !voice_2@sound !voice_3@sound !voice_4@sound";
    "set_item": "set_item_us" => "
        id set_name armour_class health mana strength stamina dexterity intelligence magic_power fire_resistance
        ice_resistance lightning_resistance poison_resistance magic_resistance curse_resistance experience_percent
        gold_percent bonus selector_a value_a selector_b value_b
        !unused_24 !unused_25 !unused_26 !unused_27 !unused_28 !unused_29 !unused_30 !unused_31 !unused_32
        !unused_33 !unused_34 !unused_35 !unused_36";
    "caption": "caption_us" => "caption_id text start_time end_time";
    "review_cospre": "review_cospre_us" => "item race name description sub_tab";
    "review_transform": "review_transform_us" => "item transformation@skill_magic_6 name description sub_tab nation";
    "fortune": "fortune_us" => "id card stars title text weight";
    "npcmopmap_info": "npcmopmap_info_us" => "id !prototype_id zone_and_village x z name kind";
    "tiptable": "tiptable_us" => "id title body level_min level_max experience_min experience_max quest_number quest_state tip_number";
    "skill_magic_1": "skill_magic_1" => "
        skill_id@skill_magic_main !success_type !hit_rate_percent !damage_percent !delay !combo_type !combo_count
        !combo_damage !valid_angle animation_one_hand animation_two_hand !unused";
    "skill_magic_2": "skill_magic_2" => "
        skill_id@skill_magic_main projectile_flight_mode !hit_rate_percent !damage_percent range_percent arrows";
    "skill_magic_3": "skill_magic_3" => "
        skill_id@skill_magic_main radius damage_kind initial_health total_health duration element";
    "skill_magic_4": "skill_magic_4" => "
        skill_id@skill_magic_main buff_type radius duration attack_speed_percent move_speed_percent armour armour_percent
        attack_percent magic_attack_percent health health_percent mana mana_percent strength stamina dexterity
        intelligence magic_power fire_resistance cold_resistance lightning_resistance magic_resistance disease_resistance
        poison_resistance !special_amount";
    "skill_magic_6": "skill_magic_6" => "
        skill_id@skill_magic_main !display_name !native_name size_percent looks@npc_looks !duration !siege_7 !siege_8
        speed !siege_10 !siege_11 !siege_12 !siege_13 !siege_14 !siege_15 !siege_16 !siege_17 !siege_18 !siege_19
        !siege_20 clear_buffs allowed_classes kind scroll_count uninterruptible !unused
        right_hand@item_org left_hand@item_org nation";
    "skill_magic_7": "skill_magic_7" => "skill_id@skill_magic_main radius";
    "skill_magic_9": "skill_magic_9" => "
        skill_id@skill_magic_main !display_name !native_name !unused_4 !guard_nation !guard_npc@npc kind !sub_kind
        !unused_9 !unused_10 duration !unused_12 !unused_13 !unused_14";
    "newchrvalue": "newchrvalue" => "
        id !race_name strength stamina dexterity intelligence magic_power free_points right_hand@item_org left_hand@item_org
        upper@item_org lower@item_org !face@item_org hands@item_org feet@item_org hair@item_org
        extra1@item_org extra2@item_org extra3@item_org extra4@item_org";
    "sound": "sound" => "sound_id file !kind !instance_count";
};

// 51g §2.4 lists the layout stems and marks columns with no reader.
const UI_COLUMNS: &str = "
    nation !co_login ka_cmd co_chatting_box co_information_box !ka_statebar co_various_frame co_page_state
    co_page_clan !ka_page_quest co_page_friends co_inventory co_transaction co_droppeditem co_targetbar
    misc_co_targetsymbol_n3shape ka_skilltree co_hotkey !ka_minimap co_party co_partyboard co_help ka_notice
    ka_charactercreate !ka_characterselect co_tooltip co_messagebox co_loading co_iteminfo ka_personaltrade
    ka_personaltradeedit co_smith ka_warp ka_change co_tooltop_repair co_talk !co_list2 co_knightsoperation
    co_changeclass co_endmessage co_warehouse co_change co_change_bill co_inn co_creat_clan ka_saleboard
    co_saleboardselection co_saleboardmemo co_saleboardmemolist !co_questmenu !co_questtalk co_quest_edit
    co_dead el_loading ka_loading !co_nationselect !ka_chat_small !ka_msgoutput_small co_itemupgrade
    co_duelcreate co_duellist co_duelmessagebox co_dueleditmsg co_duellobby !co_questcontent
    co_duelitemcount co_tradeinventory co_tradebuyinventory co_tradeitemdisplay co_tradeprice co_tradecount
    co_trademessagebox co_page_knights co_page_knights_union_main co_page_knights_union_sub ka_cmdlist
    co_cmdedit co_knights_crest co_shoppingmall !ka_levelguide co_warfarenpc co_warfarepetition
    co_castleunion co_warfareschedule co_exitmenu co_resurrection co_idchange co_id co_id_check
    co_warfareadministrationnpc co_warfaretaxtariff ka_warfaremantlelist co_knightsmantleshop
    co_warfaretaxcollection co_warfaretaxrate co_warfaretaxmsg ka_catapult co_disguisering co_msgboxok
    co_msgboxokcancel co_whisper_open co_whisper_close co_knights_crest_chr co_warning co_conversation
    !co_blog co_inn_password co_rookietip co_webpage co_partyboard_message co_symbol co_rental_npc
    co_rental_transaction co_rental_entry co_rental_item co_rental_message co_rental_count !co_netdio
    ka_login_intro co_login_intro_sub co_characterselect co_charactercreate co_other_state !co_ppcard_begin
    !co_ppcard_list !co_ppcard_regist !co_ppcard_message !co_ppcard_buylist !co_ppcard_myinfo
    co_nation_select co_usa_logo co_monster co_nationtaxnpc co_nationtaxrate co_msgboxok_king
    co_msgboxokcancel_king co_king_electionboard co_king_electionlist co_king_electionmain
    co_king_memberrecommend co_king_electionregist co_ringupgrade co_upgradeselect co_trademessage
    co_piecechange co_time co_map1024 co_map1280 co_map1600 co_mailsystem_alarm co_mailsystem
    co_mailsystem_read co_mailsystem_list co_show_icon co_changename co_buffer co_taskbar_main
    co_taskbar_sub co_hpbar co_minimap co_seed_helper co_quest_seed co_quest_npc_talk co_quest_npc_menu
    co_quest_viewer co_quest_map co_quest_requital co_quest_completed co_quest_mainstory_1
    co_quest_mainstory_2 co_quest_mainstory_3 !agreement_tw co_eventpremium co_eventnotice co_eventquest
    co_eventcontent co_maintopnotice co_minimenu co_loading_event co_durability co_tradeitemdisplayspecial
    ui_us_co_check_uif co_item_seal co_pet_various_frame co_pet_page_state co_pet_page_inventory
    co_pet_page_skil co_pet_hotkey co_pet_quest co_pet_hpbar co_cos_2 co_partyboard_message_2
    co_party_access_close co_party_access_open co_character_seal co_character_seal_trans
    co_character_seal_tooltip co_introduction co_insertid !co_page_force_king !co_page_force_officer
    !co_page_force_member co_force_join co_palette co_clan_clanpoint co_clan_realmpointsave
    co_clan_leadertransfer co_pet_balloon co_pointlist co_pointshow co_radder co_quest_mini_tip
    co_check_button co_voteboard co_king_lunamap co_loading_luna co_chat_creat co_caht_main co_chat_into
    co_chat_name co_fortune co_chat_minimenu co_movie_save co_movie_resolution co_movie_result
    co_file_select";
