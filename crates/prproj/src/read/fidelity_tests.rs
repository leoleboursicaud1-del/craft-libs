//! Original synthetic format fixtures, not private project data. MIT OR Apache-2.0.
use super::*;

fn fixture() -> String {
    let t = TICKS_PER_SECOND;
    format!(
        r#"<PremiereData>
<Sequence ObjectUID="s"><Name>Example</Name><TrackGroups><TrackGroup><Second ObjectRef="vg"/></TrackGroup><TrackGroup><Second ObjectRef="ag"/></TrackGroup></TrackGroups></Sequence>
<VideoTrackGroup ObjectID="vg"><TrackGroup><FrameRate>10584000000</FrameRate><Tracks><Track ObjectURef="vt"/></Tracks></TrackGroup></VideoTrackGroup>
<AudioTrackGroup ObjectID="ag"><TrackGroup><FrameRate>7938000</FrameRate><Tracks><Track ObjectURef="at"/></Tracks></TrackGroup></AudioTrackGroup>
<VideoClipTrack ObjectUID="vt"><ClipTrack><Track><Index>0</Index></Track><ClipItems><TrackItems><TrackItem ObjectRef="v"/></TrackItems></ClipItems></ClipTrack></VideoClipTrack>
<AudioClipTrack ObjectUID="at"><ClipTrack><Track><Index>0</Index></Track><ClipItems><TrackItems><TrackItem ObjectRef="a"/></TrackItems></ClipItems></ClipTrack></AudioClipTrack>
<VideoClipTrackItem ObjectID="v"><ClipTrackItem><TrackItem><Start>{start}</Start><End>{end}</End></TrackItem><SubClip ObjectRef="sv"/></ClipTrackItem></VideoClipTrackItem>
<AudioClipTrackItem ObjectID="a"><ClipTrackItem><ComponentOwner><Components ObjectRef="chain"/></ComponentOwner><TrackItem><Start>{start}</Start><End>{end}</End></TrackItem><SubClip ObjectRef="sa"/></ClipTrackItem></AudioClipTrackItem>
<SubClip ObjectID="sv"><Name>example.mov</Name><Clip ObjectRef="vc"/></SubClip><SubClip ObjectID="sa"><Name>example.mov</Name><Clip ObjectRef="ac"/></SubClip>
<VideoClip ObjectID="vc"><InPoint>{t}</InPoint><OutPoint>{start}</OutPoint><PlaybackSpeed>1</PlaybackSpeed></VideoClip>
<AudioClip ObjectID="ac"><InPoint>{t}</InPoint><OutPoint>{start}</OutPoint><PlaybackSpeed>1</PlaybackSpeed></AudioClip>
<Media><Title>example.mov</Title><FilePath>example.mov</FilePath></Media>
<Link ObjectID="link"><TrackItemGroup><TrackItems><TrackItem ObjectRef="v"/><TrackItem ObjectRef="a"/></TrackItems></TrackItemGroup></Link>
<AudioComponentChain ObjectID="chain"><Components><Component ObjectRef="volume"/><Component ObjectRef="channels"/></Components></AudioComponentChain>
<AudioFilterComponent ObjectID="volume"><AudioComponent><Component><Params><Param Index="1" ObjectRef="level"/></Params></Component></AudioComponent><FilterMatchName>Internal Volume Stereo</FilterMatchName></AudioFilterComponent>
<AudioComponentParam ObjectID="level"><Name>Level</Name><CurrentValue>0.1778279410038923</CurrentValue><Keyframes>{t},0.1778279410038923,0,0;{two},0,0,0;{start},0.1778279410038923,0,0;</Keyframes></AudioComponentParam>
<AudioFilterComponent ObjectID="channels"><AudioComponent><Component><Params><Param Index="1" ObjectRef="left"/><Param Index="2" ObjectRef="right"/></Params></Component></AudioComponent><FilterMatchName>Internal Channel Volume Stereo</FilterMatchName></AudioFilterComponent>
<AudioComponentParam ObjectID="left"><Name>Left</Name><CurrentValue>0.08912509381337455</CurrentValue></AudioComponentParam>
<AudioComponentParam ObjectID="right"><Name>Right</Name><CurrentValue>0.1778279410038923</CurrentValue></AudioComponentParam>
</PremiereData>"#,
        start = 3 * t,
        end = 5 * t,
        t = t,
        two = 2 * t
    )
}

#[test]
fn sequence_audio_rate_comes_from_audio_group_not_video_or_default() {
    let (tree, _) = read_test(fixture().as_bytes()).unwrap();
    assert_eq!(tree.sequences[0].sample_rate, Some(32000));
    assert_eq!(tree.sequences[0].frame_rate, Some(FrameRate::FPS_24));
    let absent = fixture().replace("<FrameRate>7938000</FrameRate>", "");
    let (tree, _) = read_test(absent.as_bytes()).unwrap();
    assert_eq!(tree.sequences[0].sample_rate, None);
}

#[test]
fn explicit_links_survive_without_linking_unrelated_aligned_items() {
    let (tree, _) = read_test(fixture().as_bytes()).unwrap();
    let v = &tree.sequences[0].tracks[0].items[0];
    let a = &tree.sequences[0].tracks[1].items[0];
    assert!(v.link.is_some());
    assert_eq!(v.link, a.link);
    assert_eq!((v.start, v.source_in, v.end - v.start), (Tick(3 * TICKS_PER_SECOND), Tick(TICKS_PER_SECOND), Tick(2 * TICKS_PER_SECOND)));
    let xml = fixture().replace(
        r#"<Link ObjectID="link"><TrackItemGroup><TrackItems><TrackItem ObjectRef="v"/><TrackItem ObjectRef="a"/></TrackItems></TrackItemGroup></Link>"#,
        "",
    );
    let (tree, _) = read_test(xml.as_bytes()).unwrap();
    assert!(tree.sequences[0].tracks.iter().flat_map(|t| &t.items).all(|c| c.link.is_none()));
}

#[test]
fn intrinsic_audio_keeps_source_time_keys_silence_and_channel_levels() {
    let (tree, report) = read_test(fixture().as_bytes()).unwrap();
    let c = &tree.sequences[0].tracks[1].items[0];
    let param = &c.audio["volume.level"];
    assert_eq!(param.keyframes.len(), 3);
    assert_eq!(param.keyframes[0].time, Tick(TICKS_PER_SECOND));
    assert_eq!(param.keyframes[1].value, Value::Float(0.0));
    assert!(level_db(param.keyframes[0].value.as_f64().unwrap()).abs() < 1e-6);
    assert!((level_db(c.audio["channel_volume.left"].value.as_f64().unwrap()) + 6.0).abs() < 1e-6);
    assert!(!report.entries.iter().any(|e| e.message.contains("Internal Volume Stereo")));
}

#[test]
fn hostile_audio_values_and_link_graphs_fail_without_panicking() {
    for rate in ["0", "-1", "NaN", "1.5", "9223372036854775808", "1"] {
        let xml = fixture().replace("<FrameRate>7938000</FrameRate>", &format!("<FrameRate>{rate}</FrameRate>"));
        let result = std::panic::catch_unwind(|| read_test(xml.as_bytes()));
        assert!(result.is_ok());
        assert!(result.unwrap().is_err(), "{rate}");
    }
    for bad in ["NaN", "inf", "-1", "2", "1e999"] {
        let xml = fixture().replace("<CurrentValue>0.1778279410038923</CurrentValue>", &format!("<CurrentValue>{bad}</CurrentValue>"));
        let result = std::panic::catch_unwind(|| read_test(xml.as_bytes()));
        assert!(result.is_ok());
        assert!(result.unwrap().is_err(), "{bad}");
    }
    let xml = fixture().replace(
        "</PremiereData>",
        r#"<Link ObjectID="another-link"><TrackItemGroup><TrackItems><TrackItem ObjectRef="a"/></TrackItems></TrackItemGroup></Link></PremiereData>"#,
    );
    assert!(read_test(xml.as_bytes()).is_err());
    for key in ["-1,0;", "9223372036854775808,0;", "1,NaN;", "1,0;1,0;", "1,0;".repeat(10001).as_str()] {
        let xml = fixture();
        let a = xml.find("<Keyframes>").unwrap() + "<Keyframes>".len();
        let b = xml.find("</Keyframes>").unwrap();
        let xml = format!("{}{}{}", &xml[..a], key, &xml[b..]);
        let result = std::panic::catch_unwind(|| read_test(xml.as_bytes()));
        assert!(result.is_ok());
        assert!(result.unwrap().is_err());
    }
}

#[test]
fn old_provenance_defaults_and_new_audio_controls_round_trip() {
    let (tree, _) = read_test(fixture().as_bytes()).unwrap();
    let mut json = serde_json::to_value(&tree).unwrap();
    let read: Document = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(read.sequences[0].sample_rate, Some(32000));
    assert!(!read.sequences[0].tracks[1].items[0].audio["volume.level"].keyframes.is_empty());
    for seq in json["sequences"].as_array_mut().unwrap() {
        seq.as_object_mut().unwrap().remove("sample_rate");
        for track in seq["tracks"].as_array_mut().unwrap() {
            for item in track["items"].as_array_mut().unwrap() {
                item.as_object_mut().unwrap().remove("link");
                item.as_object_mut().unwrap().remove("audio");
            }
        }
    }
    let old: Document = serde_json::from_value(json).unwrap();
    assert_eq!(old.sequences[0].sample_rate, None);
    assert!(old.sequences[0].tracks[1].items[0].audio.is_empty());
}

#[test]
fn provenance_omits_the_internal_title_map_and_reads_older_trees() {
    let (tree, report) = read_test(fixture().as_bytes()).unwrap();
    assert!(report.mentions("title fallback"), "the fixture resolves its media by title: {report:?}");
    let mut json = serde_json::to_value(&tree).unwrap();
    assert!(json.get("media").is_none(), "titles resolve references during the read; each item records its path");
    // Trees saved by earlier imports carried that map; they still read.
    json["media"] = serde_json::json!({"example.mov": "example.mov"});
    let old: Document = serde_json::from_value(json).unwrap();
    assert_eq!(old.sequences[0].tracks[0].items[0].media_path.as_deref(), Some("example.mov"));
}

#[test]
fn oversized_link_identifiers_are_rejected_before_per_clip_copying() {
    let xml = fixture().replace("ObjectID=\"link\"", &format!("ObjectID=\"{}\"", "x".repeat(4097)));
    let result = std::panic::catch_unwind(|| read_test(xml.as_bytes()));
    assert!(result.is_ok());
    match result.unwrap() {
        Err(error) => assert!(error.to_string().contains("link group identifier is too long")),
        Ok(_) => panic!("an oversized shared link identifier was accepted"),
    }
}

#[test]
fn intrinsic_audio_is_matched_by_index_not_by_localised_name() {
    // Hand-written: a Spanish Premiere names the parameters Nivel / Izquierda / Derecha, and a
    // mono clip's volume is `Internal Volume Mono`; the `Param@Index` layout is the same.
    let english = fixture();
    let localised = english
        .replace("<Name>Level</Name>", "<Name>Nivel</Name>")
        .replace("<Name>Left</Name>", "<Name>Izquierda</Name>")
        .replace("<Name>Right</Name>", "<Name>Derecha</Name>")
        .replace("Internal Volume Stereo", "Internal Volume Mono");
    let params = |xml: &str| {
        let (tree, _) = read_test(xml.as_bytes()).unwrap();
        let c = &tree.sequences[0].tracks[1].items[0];
        (c.audio["volume.level"].keyframes.len(), level_db(c.audio["channel_volume.left"].value.as_f64().unwrap()))
    };
    let (keys, left) = params(&localised);
    assert_eq!((keys, left), params(&english));
    assert_eq!(keys, 3);
    assert!((left + 6.0).abs() < 1e-6);
}

fn with_fader(mute: &str) -> String {
    fixture().replace(
        "<ClipItems><TrackItems><TrackItem ObjectRef=\"a\"/></TrackItems></ClipItems></ClipTrack>",
        "<ClipItems><TrackItems><TrackItem ObjectRef=\"a\"/></TrackItems></ClipItems></ClipTrack><AudioTrack><ComponentOwner><Components ObjectRef=\"tchain\"/></ComponentOwner></AudioTrack>",
    )
    .replace(
        "</PremiereData>",
        &format!(
            r#"<AudioComponentChain ObjectID="tchain"><ComponentChain><Components><Component Index="0" ObjectRef="fader"/></Components></ComponentChain></AudioComponentChain>
<AudioFader ObjectID="fader"><AudioComponent><Component><Params><Param Index="0" ObjectRef="fvol"/><Param Index="1" ObjectRef="fmute"/></Params></Component></AudioComponent></AudioFader>
<AudioComponentParam ObjectID="fvol"><Name>Volumen</Name></AudioComponentParam>
<AudioComponentParam ObjectID="fmute"><Name>Silenciar</Name>{mute}</AudioComponentParam></PremiereData>"#
        ),
    )
}

#[test]
fn a_track_muted_on_its_fader_imports_muted() {
    // Hand-written after the shape Premiere writes: the mute is the fader's second parameter,
    // whose name is localised; `IsMuted` stays false.
    let muted = |xml: &str| {
        let (tree, report) = read_test(xml.as_bytes()).unwrap();
        (tree.sequences[0].tracks[1].muted, report)
    };
    assert!(muted(&with_fader("<StartKeyframe>-91445760000000000,true,0,0,0,0,0,0</StartKeyframe><CurrentValue>true</CurrentValue>")).0);
    assert!(muted(&with_fader("<StartKeyframe>-91445760000000000,true,0,0,0,0,0,0</StartKeyframe>")).0);
    assert!(!muted(&with_fader("")).0);
    assert!(!muted(&with_fader("<CurrentValue>false</CurrentValue>")).0);
    assert!(!muted(&fixture()).0);
    let (on, report) = muted(&with_fader("<CurrentValue>true</CurrentValue><Keyframes>0,true;254016000000,false;</Keyframes>"));
    assert!(on);
    assert!(report.entries.iter().any(|e| e.message.contains("track mute automation")));
}

#[test]
fn track_mute_automation_imports_the_starting_value_not_the_current_one() {
    // Hand-written: with mute automation, `CurrentValue` can differ from the value the sequence
    // starts with, which `StartKeyframe` stores; the import uses the starting value.
    let muted = |start: bool, current: bool, keys: &str| {
        let mute = format!("<StartKeyframe>-91445760000000000,{start},0,0,0,0,0,0</StartKeyframe><CurrentValue>{current}</CurrentValue>{keys}");
        let (tree, report) = read_test(with_fader(&mute).as_bytes()).unwrap();
        (tree.sequences[0].tracks[1].muted, report)
    };
    let (on, report) = muted(false, true, "<Keyframes>0,false;254016000000,true;</Keyframes>");
    assert!(!on, "{report:?}");
    assert!(report.entries.iter().any(|e| e.message.contains("track mute automation") && e.message.contains("starting value")));
    assert!(muted(true, false, "<Keyframes>0,true;254016000000,false;</Keyframes>").0);
    // Without automation the current value is the track's mute.
    assert!(muted(false, true, "").0);
    assert!(!muted(true, false, "<Keyframes> </Keyframes>").0);
}

#[test]
fn the_sequence_frame_is_the_video_frame_rect_not_the_preview_size() {
    let rect = |r: &str| fixture().replace("<FrameRate>10584000000</FrameRate>", &format!("<FrameRate>10584000000</FrameRate>{r}"));
    let size = |xml: &str| {
        let xml = xml.replace(
            "<Name>Example</Name>",
            "<Name>Example</Name><Node><Properties><MZ.Sequence.PreviewFrameSizeWidth>1920</MZ.Sequence.PreviewFrameSizeWidth><MZ.Sequence.PreviewFrameSizeHeight>1080</MZ.Sequence.PreviewFrameSizeHeight></Properties></Node>",
        );
        read_test(xml.as_bytes()).map(|(tree, _)| (tree.sequences[0].width, tree.sequences[0].height))
    };
    // FrameRect is a sibling of the inner TrackGroup in the files Premiere writes.
    let outside = |r: &str| rect("").replace("</TrackGroup></VideoTrackGroup>", &format!("</TrackGroup>{r}</VideoTrackGroup>"));
    assert_eq!(size(&outside("<FrameRect>0,0,2560,1440</FrameRect>")).unwrap(), (2560, 1440));
    assert_eq!(size(&fixture()).unwrap(), (1920, 1080));
    for bad in ["0,0,2560", "10,0,0,1440", "0,0,x,1440", "0,0,0,0", "0,0,99999999,1"] {
        let result = std::panic::catch_unwind(|| size(&outside(&format!("<FrameRect>{bad}</FrameRect>"))));
        assert!(result.is_ok());
        assert!(result.unwrap().is_err(), "{bad}");
    }
}

#[test]
fn a_volume_component_named_only_by_match_name_is_still_volume() {
    // The caller accepts `MatchName` before `FilterMatchName`; the reader must agree, or the
    // level would land on Channel Volume's Left.
    let xml = fixture().replace(
        "<FilterMatchName>Internal Volume Stereo</FilterMatchName></AudioFilterComponent>",
        "<MatchName>Internal Volume Stereo</MatchName></AudioFilterComponent>",
    );
    let (tree, _) = read_test(xml.as_bytes()).unwrap();
    let c = &tree.sequences[0].tracks[1].items[0];
    assert_eq!(c.audio["volume.level"].keyframes.len(), 3);
    assert!((level_db(c.audio["channel_volume.left"].value.as_f64().unwrap()) + 6.0).abs() < 1e-6);
}

#[test]
fn audio_clip_gain_is_read_and_defaults_to_unity() {
    let (tree, _) = read_test(fixture().as_bytes()).unwrap();
    let plain = &tree.sequences[0].tracks[1].items[0];
    assert_eq!(plain.gain, 1.0);
    let lowered = fixture()
        .replace("<PlaybackSpeed>1</PlaybackSpeed></AudioClip>", "<PlaybackSpeed>1</PlaybackSpeed><Gain>0.10000000149011612</Gain></AudioClip>");
    let (tree, _) = read_test(lowered.as_bytes()).unwrap();
    let item = &tree.sequences[0].tracks[1].items[0];
    assert!(item.gain < plain.gain, "a clip turned down in Premiere must read quieter than one left at 0 dB");
    let broken = fixture().replace("<PlaybackSpeed>1</PlaybackSpeed></AudioClip>", "<PlaybackSpeed>1</PlaybackSpeed><Gain>loud</Gain></AudioClip>");
    assert!(read_test(broken.as_bytes()).is_err());
}

#[test]
fn a_sequence_saved_without_a_name_does_not_refuse_the_project() {
    // Premiere saves multi-camera source sequences with no `Name`.
    let unnamed = fixture().replace(
        "</PremiereData>",
        r#"<Sequence ObjectUID="multicam"><TrackGroups></TrackGroups></Sequence>
</PremiereData>"#,
    );
    let (tree, _) = read_test(unnamed.as_bytes()).unwrap();
    assert!(tree.sequences.iter().any(|s| s.name == "Example"));
}

#[test]
fn a_track_turned_down_on_its_fader_reads_quieter() {
    // The fader's first parameter is its volume, a linear factor; an unset fader stores no value.
    let volume = |xml: &str| read_test(xml.as_bytes()).unwrap().0.sequences[0].tracks[1].volume;
    let unset = volume(&with_fader(""));
    assert_eq!(unset, 1.0);
    let lowered = with_fader("").replace(
        r#"<Name>Volumen</Name></AudioComponentParam>"#,
        r#"<Name>Volumen</Name><StartKeyframe>-91445760000000000,0.100000023842,0,0,0,0,0,0</StartKeyframe><CurrentValue>0.10000002384185791</CurrentValue></AudioComponentParam>"#,
    );
    assert!(volume(&lowered) < unset);
}

#[test]
fn a_transform_zoom_is_read_by_parameter_id_with_its_keyframes() {
    // Hand-written after the shape Premiere writes; names are localised, so only ParameterID counts.
    let xml = fixture()
        .replace(
            r#"<VideoClipTrackItem ObjectID="v"><ClipTrackItem>"#,
            r#"<VideoClipTrackItem ObjectID="v"><ClipTrackItem><ComponentOwner><Components ObjectRef="vchain"/></ComponentOwner>"#,
        )
        .replace(
            "</PremiereData>",
            r#"<VideoComponentChain ObjectID="vchain"><ComponentChain><Components><Component Index="0" ObjectRef="geo"/></Components></ComponentChain></VideoComponentChain>
<VideoFilterComponent ObjectID="geo"><Component><Params><Param Index="1" ObjectRef="gpos"/><Param Index="3" ObjectRef="gscale"/><Param Index="9" ObjectRef="gshutter"/></Params><DisplayName>Transformation</DisplayName></Component><MatchName>AE.ADBE Geometry2</MatchName></VideoFilterComponent>
<VideoComponentParam ObjectID="gpos"><ParameterID>2</ParameterID><Name>Position</Name><CurrentValue>0.25:0.5</CurrentValue></VideoComponentParam>
<VideoComponentParam ObjectID="gscale"><ParameterID>3</ParameterID><Name>Hauteur d'échelle</Name><StartKeyframe>-91445760000000000,100.,0,0,0,0,0,0</StartKeyframe><IsTimeVarying>true</IsTimeVarying><Keyframes>0,100.,0,0;254016000000,130.,0,0;</Keyframes></VideoComponentParam>
<VideoComponentParam ObjectID="gshutter"><ParameterID>9</ParameterID><Name>Utiliser l'angle</Name><CurrentValue>true</CurrentValue></VideoComponentParam>
</PremiereData>"#,
        );
    let (tree, report) = read_test(xml.as_bytes()).unwrap();
    let t = &tree.sequences[0].tracks[0].items[0].transform;
    let zoom = &t["scale_height"].keyframes;
    assert!(zoom.len() == 2 && zoom[0].value != zoom[1].value, "the zoom's keyframes must survive");
    assert!(matches!(t["position"].value, Value::Point { x, .. } if x < 0.5));
    // Stored as "use the sequence's shutter angle": the effect's own angle is then off.
    assert_eq!(t["shutter_override"].value, Value::Bool(false));
    assert!(!report.entries.iter().any(|e| e.message.contains("Transformation not rendered")));
}

#[test]
fn a_multicamera_clip_keeps_the_camera_it_shows() {
    let xml = fixture().replace(
        "<PlaybackSpeed>1</PlaybackSpeed></VideoClip>",
        "<PlaybackSpeed>1</PlaybackSpeed><SelectedTrackIndex>1</SelectedTrackIndex><IsMulticam>true</IsMulticam></VideoClip>",
    );
    let (tree, _) = read_test(xml.as_bytes()).unwrap();
    let items = tree.sequences[0].tracks.iter().flat_map(|t| &t.items);
    let angles: Vec<_> = items.map(|i| i.multicam_angle).collect();
    assert!(angles.contains(&Some(1)), "the video clip shows the second camera");
    assert!(angles.contains(&None), "an audio clip carries no camera");
    let (plain, _) = read_test(fixture().as_bytes()).unwrap();
    assert!(plain.sequences[0].tracks.iter().flat_map(|t| &t.items).all(|i| i.multicam_angle.is_none()));
}

#[test]
fn a_second_transform_on_a_clip_is_kept_after_the_first() {
    let geo = |id: &str, param: &str, scale: &str| {
        format!(
            r#"<VideoFilterComponent ObjectID="{id}"><Component><Params><Param Index="3" ObjectRef="{param}"/></Params></Component><MatchName>AE.ADBE Geometry2</MatchName></VideoFilterComponent>
<VideoComponentParam ObjectID="{param}"><ParameterID>3</ParameterID><CurrentValue>{scale}</CurrentValue></VideoComponentParam>"#
        )
    };
    let xml = fixture()
        .replace(
            r#"<VideoClipTrackItem ObjectID="v"><ClipTrackItem>"#,
            r#"<VideoClipTrackItem ObjectID="v"><ClipTrackItem><ComponentOwner><Components ObjectRef="vchain"/></ComponentOwner>"#,
        )
        .replace(
            "</PremiereData>",
            &format!(
                r#"<VideoComponentChain ObjectID="vchain"><ComponentChain><Components><Component Index="0" ObjectRef="g1"/><Component Index="1" ObjectRef="g2"/></Components></ComponentChain></VideoComponentChain>
{}
{}
</PremiereData>"#,
                geo("g1", "s1", "150"),
                geo("g2", "s2", "80")
            ),
        );
    let (tree, report) = read_test(xml.as_bytes()).unwrap();
    let item = &tree.sequences[0].tracks[0].items[0];
    assert_eq!(item.transform["scale_height"].value, Value::Float(150.0));
    assert_eq!(item.extra_transforms.len(), 1);
    assert_eq!(item.extra_transforms[0]["scale_height"].value, Value::Float(80.0));
    assert!(!report.entries.iter().any(|e| e.message.contains("Geometry2")));
}

#[test]
fn a_mirror_is_read_with_its_center_and_angle() {
    let xml = fixture()
        .replace(
            r#"<VideoClipTrackItem ObjectID="v"><ClipTrackItem>"#,
            r#"<VideoClipTrackItem ObjectID="v"><ClipTrackItem><ComponentOwner><Components ObjectRef="vchain"/></ComponentOwner>"#,
        )
        .replace(
            "</PremiereData>",
            r#"<VideoComponentChain ObjectID="vchain"><ComponentChain><Components><Component Index="0" ObjectRef="m"/></Components></ComponentChain></VideoComponentChain>
<VideoFilterComponent ObjectID="m"><Component><Params><Param Index="0" ObjectRef="mc"/><Param Index="1" ObjectRef="ma"/></Params><DisplayName>Miroir</DisplayName></Component><MatchName>AE.ADBE Mirror</MatchName></VideoFilterComponent>
<VideoComponentParam ObjectID="mc"><ParameterID>1</ParameterID><Name>Centre</Name><CurrentValue>0.25:0.5</CurrentValue></VideoComponentParam>
<VideoComponentParam ObjectID="ma"><ParameterID>2</ParameterID><Name>Angle</Name><CurrentValue>-90</CurrentValue></VideoComponentParam>
</PremiereData>"#,
        );
    let (tree, report) = read_test(xml.as_bytes()).unwrap();
    let item = &tree.sequences[0].tracks[0].items[0];
    let (effect, controls) = &item.mapped_effects[0];
    assert_eq!(effect, "mirror");
    assert!(matches!(controls["center"].value, Value::Point { x, .. } if x < 0.5));
    assert_eq!(controls["angle"].value, Value::Float(-90.0));
    assert!(!report.entries.iter().any(|e| e.message.contains("Mirror")));
}

#[test]
fn a_dynamic_link_clip_names_the_composition_it_plays() {
    // The clip names its source media, as Premiere writes it.
    let xml = fixture().replace(r#"<VideoClip ObjectID="vc">"#, r#"<VideoClip ObjectID="vc"><Source ObjectRef="src"/>"#).replace(
        "<Media><Title>example.mov</Title><FilePath>example.mov</FilePath></Media>",
        r#"<VideoMediaSource ObjectID="src"><MediaSource><Media ObjectURef="m"/></MediaSource></VideoMediaSource>
<Media ObjectUID="m"><Title>chapter_1/animations.aep</Title><FilePath>/projects/animations.aep</FilePath></Media>"#,
    );
    let (tree, _) = read_test(xml.as_bytes()).unwrap();
    let item = &tree.sequences[0].tracks[0].items[0];
    assert_eq!(item.dynamic_link.as_deref(), Some("chapter_1"));
    let (plain, _) = read_test(fixture().as_bytes()).unwrap();
    assert!(plain.sequences[0].tracks.iter().flat_map(|t| &t.items).all(|i| i.dynamic_link.is_none()));
}
