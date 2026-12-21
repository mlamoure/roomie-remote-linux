use super::*;

#[test]
fn identifies_players_by_brand_and_model_only() {
    let devices = [
        json!({"uuid":"a", "brand":"Apple", "model":"Apple TV AirPlay"}),
        json!({"uuid":"b", "brand":"Apple", "model":"Apple TV"}),
        json!({"uuid":"c", "brand":"Other", "model":"Apple TV"}),
        json!({"uuid":"d", "brand":"Apple", "name":"Apple TV", "model":"HomePod"}),
        json!({}),
    ];
    assert_eq!(
        apple_tv_ids(&devices),
        HashSet::from(["a".into(), "b".into()])
    );
}

#[test]
fn redirects_only_standard_commands_on_the_same_device() {
    for (menu, target) in [
        (json!({"deviceuuid":"a","command":"MENU"}), Some("a")),
        (json!({"deviceuuid":"b","command":"MENU"}), None),
        (json!({"deviceuuid":"a","command":"CUSTOM"}), None),
        (Value::Null, None),
    ] {
        let caps: CapabilitiesResponse = serde_json::from_value(json!({"buttons":{
            "Back":{"deviceuuid":"a","command":"BACK"}, "Menu":menu
        }}))
        .unwrap();
        assert_eq!(caps.back_target(), target);
    }
}

#[test]
fn preserves_other_keys_and_normal_back() {
    let mut controls = Controls {
        buttons: HashSet::new(),
        back_uses_menu: false,
    };
    assert_eq!(controls.resolve("Back"), "Back");
    controls.back_uses_menu = true;
    assert_eq!(controls.resolve("Back"), "Menu");
    assert_eq!(controls.resolve("Home"), "Home");
    assert_eq!(controls.resolve("Menu"), "Menu");
}
