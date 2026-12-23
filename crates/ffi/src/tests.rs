use super::*;

fn call(handle: *mut Handle, bytes: &[u8]) -> Value {
    let request = CString::new(bytes).unwrap();
    unsafe {
        let ptr = simcore_request(handle, request.as_ptr());
        assert!(!ptr.is_null());
        let response = serde_json::from_slice(CStr::from_ptr(ptr).to_bytes()).unwrap();
        simcore_free(ptr);
        response
    }
}

#[test]
fn borrowed_response_matches_owned_and_resets_length() {
    let h = simcore_create();
    let mut n = 0;
    for text in [
        r#"{"op":"open","directory":"relative","clock":"device"}"#,
        "{}",
        "{",
    ] {
        let request = CString::new(text).unwrap();
        let p = unsafe { simcore_request_view(h, request.as_ptr(), &mut n) };
        assert!(!p.is_null());
        let actual: Value =
            serde_json::from_slice(unsafe { std::slice::from_raw_parts(p, n) }).unwrap();
        assert_eq!(actual, call(h, text.as_bytes()));
    }
    unsafe {
        assert!(simcore_request_view(h, ptr::null(), ptr::null_mut()).is_null());
        simcore_destroy(h);
    }
}

#[test]
fn rejects_bad_inputs_without_corrupting_the_handle() {
    assert_eq!(simcore_abi_version(), 5);
    let h = simcore_create();
    for bad in [
        &b"{"[..],
        &[0xff],
        br#"{"op":"open","directory":"relative","clock":"device"}"#,
        br#"{"op":"open","directory":"relative","clock":"device","extra":1}"#,
        br#"{"op":"live_view"}"#,
    ] {
        let response = call(h, bad);
        assert_eq!(response["ok"], false);
        assert!(response["error"].is_string());
    }
    let bad_clock =
        json!({"op":"open","directory":std::env::current_dir().unwrap(),"clock":"typo"});
    let error = call(h, bad_clock.to_string().as_bytes());
    assert!(error["error"].as_str().unwrap().contains("clock"));
    assert_eq!(call(ptr::null_mut(), b"{}")["ok"], false);
    unsafe {
        let output = simcore_request(h, ptr::null());
        assert!(!output.is_null());
        simcore_free(output);
        simcore_free(ptr::null_mut());
        simcore_destroy(h);
        simcore_destroy(ptr::null_mut());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn open_read_plan_and_destroy() {
    let h = simcore_create();
    let directory = std::env::var("SIMCORE_DATA").expect("set SIMCORE_DATA to the season release");
    let directory = std::path::absolute(directory).unwrap();
    let req = |v: Value| call(h, v.to_string().as_bytes());
    let open = json!({"op":"open","directory":directory,"clock":"device"});
    assert_eq!(
        req(open.clone())["data"],
        json!({"version":"act3autochess@V3_1_1","clock":"device","combat":2.,"leader":1.5})
    );
    assert_eq!(req(open)["ok"], false);
    let plan = json!({"op":"live_plan","game_id":"g1","seat":0,"decision_id":1,
        "action":["deploy",1,9,3,"RIGHT"]});
    assert_eq!(req(plan.clone())["error"], "live_view required");
    let view = json!({"op":"live_view","game_id":"g1","mode":"mode_single_20","seats":1,"seat":0,
        "view":{"round":1,"map":"act3autochess_m02","self":{
            "strategy":null,"lp":10,"funds":4,"board":[],"temp":[],
            "hand":[{"uid":1,"kind":"chess","id":"chess_char_1_01_a","items":[]}],
            "shop":{"level":1,"upgradePrice":4,"frozen":false,"freeRefreshes":0,"refreshPrice":1,
                "slots":[{"kind":"chess","id":"chess_char_1_02_a","price":2}],"offer":null}}}});
    let read = req(view);
    assert_eq!(read["data"]["decision_id"], 1, "{read}");
    assert_eq!(
        read["data"]["legal"],
        json!([
            ["end"],
            ["buy", 0],
            ["freeze"],
            ["refresh"],
            ["levelUp"],
            ["sell", 1]
        ])
    );
    let plan = CString::new(plan.to_string()).unwrap();
    // A reply outlives its handle.
    let steps: Value = unsafe {
        let output = simcore_request(h, plan.as_ptr());
        simcore_destroy(h);
        let owned = serde_json::from_slice(CStr::from_ptr(output).to_bytes()).unwrap();
        simcore_free(output);
        owned
    };
    assert_eq!(
        steps["data"]["steps"],
        json!([{"op":"deploy","uid":1,"row":9,"col":3,"dir":"RIGHT"}])
    );
}
