import unittest
from itertools import permutations, product

from lyric_matching import artist_credit_sets, candidate_recordings, lead_artist_keys, pick_recording, profile_aliases, recording_queries


class LyricMatching(unittest.TestCase):
    track = {"title": "Song", "artist": "Artist", "duration": 212.45,
             "album": "The Album - EP", "track_number": 5}
    song = {"mid": "Abc123", "name": "Song", "title": "Song", "interval": 212,
            "album": {"title": "Different Album"}, "index_album": 1,
            "singer": [{"mid": "Artist1", "name": "Artist"}]}

    def match(self, track, songs, aliases=None):
        return pick_recording(candidate_recordings(track, songs), artist_credit_sets(track), aliases or {}, lead_artist_keys(track))

    def test_release_labels_do_not_merge_different_performances(self):
        bonus = self.track | {"title": "Song (Bonus Track)"}
        self.assertEqual(self.match(bonus, [self.song]), "Abc123")
        live = self.track | {"title": "Song (Live)", "album": "音乐会 (第五期 Live)"}
        show = self.song | {"title": "Song (Live)", "album": {"title": "音乐会 第5期"}}
        self.assertEqual(self.match(live, [show]), "Abc123")
        self.assertIsNone(self.match(live, [show | {"album": {"title": "音乐会 第6期"}}]))
        tv = self.track | {"title": "Song (TV size)"}
        self.assertIsNone(self.match(tv, [self.song]))
        self.assertEqual(self.match(tv, [self.song | {"title": "Song (歌曲) (TV size)"}]), "Abc123")

    def test_soundtrack_language_and_voice_actor_are_checked(self):
        track = self.track | {"title": 'Song (From "Movie") [English]', "artist": "Role (CV:Artist)"}
        song = self.song | {"title": "Song (English)", "album": {"title": "The Album"}}
        self.assertEqual(self.match(track, [song]), "Abc123")
        for other in ({"title": "Song (Japanese)"}, {"singer": [{"name": "Someone Else"}]},
                      {"album": {"title": "Another Film"}}, {"interval": 215}):
            self.assertIsNone(self.match(track, [song | other]))

    def test_performer_alone_needs_matching_release_slot(self):
        track = self.track | {"disc_number": 1, "artist": "Role & Artist"}
        song = self.song | {"index_album": 5, "album": {"title": "The Album"}}
        self.assertEqual(self.match(track, [song]), "Abc123")
        for conflict in ({"index_album": 2}, {"index_cd": 2}, {"interval": 210}, {"singer": [{"name": "Other"}]}):
            self.assertIsNone(self.match(track, [song | conflict]))

    def test_gem_chinese_credit_is_scoped_to_the_original_artist(self):
        track = {"title": "岩石里的花", "artist": "邓紫棋", "album": "睡皇后 - Single", "duration": 294.13}
        original = {"mid": "001A9o5D1EWzyd", "title": track["title"], "interval": 294,
                    "album": {"title": "睡皇后"}, "singer": [{"mid": "001fNHEf1SFEFN", "name": "G.E.M.邓紫棋"}]}
        cover = original | {"mid": "Cover", "singer": [{"mid": "Other", "name": "青哥"}]}
        self.assertEqual(self.match(track, [cover, original]), original["mid"])
        self.assertIsNone(self.match(track, [cover]))
        self.assertIsNone(self.match(track, [original | {"singer": [{"mid": "Other", "name": "G.E.M.邓紫棋"}]}]))

    def test_soundtrack_context_can_differ_without_matching_the_instrumental(self):
        track = {"title": "契（《古乐风华录》电视剧插曲）", "artist": "黄霄雲", "duration": 185.48,
                 "album": "契（《古乐风华录》电视剧插曲） - Single"}
        song = {"mid": "Studio", "title": "契", "name": "契", "interval": 185,
                "album": {"name": "契"}, "singer": [{"name": "黄霄雲"}]}
        backing = song | {"mid": "Backing", "title": "契（伴奏）"}
        cover = song | {"mid": "Cover", "singer": [{"name": "紫云浅浅"}]}
        self.assertEqual(recording_queries(track)[0], "契 黄霄雲")
        self.assertEqual(self.match(track, [backing, cover, song]), "Studio")
        self.assertIsNone(self.match(track, [backing, cover]))

    def test_recording_can_appear_on_another_release_and_track_number(self):
        self.assertEqual(self.match(self.track, [self.song]), "Abc123")
        alternate = self.song | {"mid": "Abc456"}
        self.assertIsNone(self.match(self.track, [self.song, alternate]))
        exact_release = alternate | {"album": {"name": "The Album"}}
        self.assertEqual(self.match(self.track, [self.song, exact_release]), "Abc456")

    def test_wrapped_mix_caption_preserves_the_specific_recording(self):
        track = self.track | {"title": "forget-me-not (unknown mix)", "artist": "ReoNa", "duration": 266.827}
        song = self.song | {"name": "forget-me-not -unknown mix-", "title": "forget-me-not -unknown mix-",
                            "interval": 266, "singer": [{"name": "ReoNa"}]}
        original = song | {"mid": "Original", "title": "forget-me-not", "name": "forget-me-not"}
        alternate = song | {"mid": "Alternate", "title": "forget-me-not (radio mix)", "name": "forget-me-not (radio mix)"}
        self.assertEqual(self.match(track, [original, alternate, song]), song["mid"])
        self.assertIsNone(self.match(track, [original, alternate]))

    def test_missing_artist_names_do_not_prove_a_recording_match(self):
        track = self.track | {"artist": ""}
        song = self.song | {"singer": [], "album": {"title": "The Album"}}
        candidates = candidate_recordings(track, [song])
        self.assertEqual([candidate.mid for candidate in candidates], [song["mid"]])
        self.assertIsNone(pick_recording(candidates, artist_credit_sets(track), {}))

    def test_verified_release_disc_and_track_match_different_artist_spellings(self):
        track = self.track | {"disc_number": 2, "provider_data": {"release_date": "2024-10-03"}}
        song = self.song | {"singer": [{"name": "別表記"}], "album": {"title": "The Album"},
                            "time_public": "2024-10-03", "index_cd": 2, "index_album": 5}
        self.assertEqual(self.match(track, [song, song | {"mid": "OtherDisc", "index_cd": 1}]), song["mid"])
        for conflict in ({"index_album": 6}, {"index_cd": 0}, {"time_public": "2024-10-04"}):
            self.assertIsNone(self.match(track, [song | conflict]))
        self.assertIsNone(self.match(track, [song | {"index_cd": 1, "singer": self.song["singer"]}]))
        self.assertIsNone(self.match(track, [song, song | {"mid": "SameSlot"}]))

    def test_shared_barcode_matches_localized_release_with_verified_position(self):
        track = self.track | {"disc_number": 1, "provider_data": {"identifiers": {"barcode": "012345678905"}}}
        song = self.song | {"singer": [{"name": "別表記"}], "index_cd": 1, "index_album": 5,
                            "album": {"title": "アルバム", "upc": "0012345678905"}}
        self.assertEqual(self.match(track, [song]), song["mid"])
        self.assertIsNone(self.match(track, [song | {"album": {"title": "The Album", "upc": "0000000000123"}}]))

    def test_localized_title_and_platform_artist_alias(self):
        track = self.track | {"title": "바보같은 Story (Remake Ver.)", "artist": "Yoari"}
        song = self.song | {"title": "바보같은 Story (傻瓜般的故事) (Remake ver.)",
                            "name": "바보같은 Story", "singer": [{"mid": "Singer123", "name": "요아리"}]}
        self.assertIsNone(self.match(track, [song]))
        aliases = profile_aliases({"basic_info": {"name": "요아리 (YOARI)"}, "ex_info": {"foreign_name": "YOARI"}})
        self.assertEqual(self.match(track, [song], {"Singer123": aliases}), "Abc123")
        self.assertIsNone(self.match(track, [song], {"Another123": aliases}))

    def test_rejects_different_performances_even_with_matching_base_title(self):
        for title in ("Song (Live at Seoul)", "Song — Live 2024", "Song (翻唱)",
                      "Song (Inst.)", "Song (Karaoke)", "Song (Piano Version)", "Song (Evening)"):
            with self.subTest(title=title):
                self.assertIsNone(self.match(self.track, [self.song | {"title": title}]))
        for field, value in (("album", {"name": "2024 演唱会"}), ("subtitle", "官方伴奏"),
                             ("singer", [{"mid": "Another123", "name": "Another Artist"}]), ("interval", 219)):
            with self.subTest(field=field):
                self.assertIsNone(self.match(self.track, [self.song | {field: value}]))

    def test_recording_evidence_is_independent_of_search_order(self):
        isrc = "USSM12100474"
        track = self.track | {"provider_data": {"identifiers": {"isrc": isrc}}}
        for soft, hard, delta in product(("", " (2023 Remaster)"),
                                        ("Instrumental", "Karaoke", "Demo", "Radio Remix"), (-2, 0, 2)):
            exact = self.song | {"mid": "Identity", "isrc": isrc, "title": "Song" + soft, "interval": 212 + delta}
            protected = self.song | {"mid": "DifferentVersion", "isrc": isrc, "title": f"Song ({hard})"}
            conflicting = self.song | {"mid": "DifferentIsrc", "isrc": "USSM12100475"}
            self.assertIsNone(self.match(track, [protected, conflicting]), (soft, hard, delta))
            for candidates in permutations((exact, protected, conflicting)):
                self.assertEqual(self.match(track, candidates), "Identity", (soft, hard, delta, candidates))

    def test_localized_live_venue_matches_the_same_release(self):
        english = "Live At Saitama Super Arena, 2025"
        japanese = "Live At さいたまスーパーアリーナ, 2025"
        album = "Ado WORLD TOUR “Hibana”"
        track = {"title": f"Stay Gold ({english})", "artist": "Ado",
                 "album": f"{album} ({english})", "duration": 234.48,
                 "provider_data": {"identifiers": {"isrc": "JPPO02602800"}}}
        live = {"mid": "000ZmkWG1H93K1", "name": "Stay Gold", "title": f"Stay Gold ({japanese})",
                "album": {"title": f"{album} ({japanese})"}, "interval": 234,
                "singer": [{"mid": "Singer123", "name": "Ado"}]}
        studio = live | {"mid": "Studio1", "title": "Stay Gold", "album": {"title": "Stay Gold - Single"}}
        self.assertEqual(self.match(track, [studio, live]), live["mid"])

        for qualifier in ("Live At Kia Center, 2025", "Live At Saitama Super Arena, 2024",
                          "Live At さいたまスーパーアリーナ, 2025, Night 2"):
            with self.subTest(qualifier=qualifier):
                self.assertIsNone(self.match(track, [live | {"album": {"title": f"{album} ({qualifier})"}}]))
        self.assertIsNone(self.match(track, [live, live | {"mid": "Another1"}]))
        self.assertIsNone(self.match(track, [live | {"isrc": "JPPO02602801"}]))

    def test_live_track_dates_must_agree_when_the_release_title_matches(self):
        album = "Ado WORLD TOUR “Hibana” (Live At Saitama Super Arena, 2025)"
        track = {"title": "Stay Gold (Live At Saitama Super Arena, 2025-04-26)",
                 "artist": "Ado", "album": album, "duration": 234.48}
        song = {"mid": "Concert2", "name": "Stay Gold",
                "title": "Stay Gold (Live At さいたまスーパーアリーナ, 2025-04-27)",
                "album": {"title": album}, "interval": 234,
                "singer": [{"mid": "Singer123", "name": "Ado"}]}
        self.assertIsNone(self.match(track, [song]))
        same_night = song | {"title": song["title"].replace("04-27", "04-26")}
        self.assertEqual(self.match(track, [same_night]), "Concert2")

    def test_release_packaging_does_not_change_recording_version(self):
        track = {"title": "Dark Side", "artist": "Kelly Clarkson", "album": "Stronger", "duration": 224.507}
        song = {"mid": "001juRY542wg5t", "name": "Dark Side", "title": "Dark Side", "interval": 224,
                "album": {"title": "Stronger (Deluxe Version)"},
                "singer": [{"name": "Kelly Clarkson"}]}
        self.assertEqual(self.match(track, [song]), song["mid"])
        remix = song | {"title": "Dark Side (Radio Remix)"}
        remaster = song | {"album": {"title": "Stronger (Deluxe Remastered Version)"}}
        self.assertIsNone(self.match(track, [remix]))
        self.assertEqual(self.match(track, [remix, remaster]), remaster["mid"])
        self.assertIsNone(self.match(track, [song, song | {"mid": "Alternate"}]))

    def test_isrc_resolves_aliases_and_conflicting_isrc_blocks_text_match(self):
        track = self.track | {"provider_data": {"identifiers": {"isrc": "US-SM1-21-00474"}}}
        conflicting = self.song | {"isrc": "USSM12100475"}
        self.assertIsNone(self.match(track, [conflicting]))
        confirmed = self.song | {"mid": "Abc456", "isrc": "USSM12100474",
                                 "name": "Translated Song", "title": "Translated Song"}
        self.assertEqual(self.match(track, [self.song, confirmed]), "Abc456")
        self.assertEqual(self.match(track, [confirmed | {"title": "Translated Song (Live)"}]), confirmed["mid"])
        self.assertIsNone(self.match(track, [confirmed | {"title": "Translated Song (Instrumental)"}]))

    def test_normalized_bilingual_title_and_differing_guest_credit_match_after_lead_alias(self):
        track = self.track | {"title": "Silent Night / 靜夜 feat. Guest (2023 Remaster)", "artist": "Jay Chou"}
        local = self.song | {"title": "静夜", "name": "静夜", "singer": [{"name": "周杰伦", "mid": "JayChou01"}]}
        self.assertIsNone(self.match(track, [local]))
        self.assertEqual(self.match(track, [local], {"JayChou01": {"jaychou"}}), local["mid"])
        self.assertIn("silent night jay chou", recording_queries(track))

    def test_clean_search_handles_compact_translation_and_unparenthesized_version(self):
        track = self.track | {"title": "Silent Night/靜夜 - 2023 Remaster", "artist": "周杰倫"}
        song = self.song | {"title": "静夜", "name": "静夜", "singer": [{"name": "周杰伦"}]}
        self.assertEqual(self.match(track, [song]), song["mid"])
        self.assertEqual(recording_queries(track)[-1], "silent night 周杰伦")
        self.assertEqual(recording_queries(track | {"title": "Song"})[-1], "song 周杰伦")

    def test_wide_duration_requires_full_title_and_loses_to_a_close_recording(self):
        wide = self.song | {"mid": "Wide123", "interval": 218, "album": {"title": "The Album"}}
        self.assertEqual(self.match(self.track, [wide]), "Wide123")
        self.assertEqual(self.match(self.track, [wide, self.song]), self.song["mid"])
        for edition in ("Song (DJ版)", "Song (Medley)", "Song (Remake)"):
            self.assertIsNone(self.match(self.track, [wide | {"title": edition, "name": edition}]))

    def test_credit_aliases_cannot_hide_a_different_coperformer(self):
        track = self.track | {"provider_data": {"artist_credits": [{"name": "Artist"}, {"name": "Guest"}]}}
        song = self.song | {"singer": self.song["singer"] + [{"mid": "Guest123", "name": "Another Artist"}]}
        self.assertIsNone(self.match(track, [song], {"Guest123": {"artist"}}))
        self.assertEqual(self.match(track, [song], {"Guest123": {"guest"}}), "Abc123")

    def test_combined_display_credit_matches_the_complete_qq_collaboration(self):
        title = "Give Myself To You"
        track = {"title": title, "artist": "TheFatRat & Laura Brehm", "album": f"{title} - Single", "duration": 170.654}
        song = {"mid": "003cTn4Y0Zi1bq", "name": title, "title": title, "interval": 170,
                "album": {"title": title}, "singer": [{"name": "TheFatRat"}, {"name": "Laura Brehm"}]}
        instrumental = song | {"mid": "0045de8T1II16s", "title": f"{title} (Instrumental)"}
        self.assertEqual(self.match(track, [instrumental, song]), song["mid"])
        self.assertEqual(self.match(track, [song | {"singer": song["singer"][::-1]}]), song["mid"])
        self.assertIsNone(self.match(track, [instrumental, song | {"singer": song["singer"][:1]}]))

    def test_comma_and_ampersand_joined_credits_match_the_complete_recording(self):
        track = self.track | {"artist": "知更鸟, HOYO-MiX & Chevy"}
        official = self.song | {"singer": [{"name": name} for name in ("知更鸟", "HOYO-MiX", "Chevy")]}
        cover = self.song | {"mid": "Cover123", "singer": [{"name": "翻唱歌手"}]}
        self.assertEqual(self.match(track, [cover, official]), official["mid"])
        self.assertIsNone(self.match(track, [official | {"singer": official["singer"][1:]}]))

    def test_ampersand_in_a_band_name_preserves_its_single_credit(self):
        track = self.track | {"artist": "Earth, Wind & Fire"}
        song = self.song | {"singer": [{"name": track["artist"]}]}
        self.assertEqual(self.match(track, [song]), song["mid"])

    def test_guest_may_appear_in_the_title_or_as_a_separate_credit(self):
        track = self.track | {"title": "Sad Sometimes (feat. 黄霄云)", "artist": "Alan Walker & CORSAK胡梦周"}
        credits = [{"name": "Alan Walker"}, {"name": "CORSAK胡梦周"}, {"name": "黄霄雲", "mid": "000oCQfT3kdonw"}]
        song = self.song | {"name": "Sad Sometimes", "title": "Sad Sometimes", "singer": credits}
        self.assertEqual(self.match(track, [song]), song["mid"])
        self.assertEqual(self.match(track, [song | {"title": track["title"], "singer": credits[:2]}]), song["mid"])
        self.assertIsNone(self.match(track, [song | {"singer": credits[:2]}]))
        self.assertIsNone(self.match(track, [song | {"singer": credits[:2] + [{"name": "Someone Else"}]}]))

    def test_same_guest_credit_can_use_character_names_or_cast_names(self):
        guest_line = "feat. YUI(CV:斉藤壮馬), RIO(CV:内田雄馬) & HoneyWorks"
        track = self.track | {"title": f"Alive ({guest_line})", "album": f"FT4 ({guest_line})", "artist": "Full Throttle4"}
        singer = [{"name": name} for name in ("Full Throttle4", "齐藤壮马", "内田雄馬", "HoneyWorks")]
        song = self.song | {"title": f"Alive （{guest_line}）", "name": "Alive", "album":{"name":"FT4"}, "singer": singer}
        self.assertEqual(self.match(track, [song]), song["mid"])
        self.assertIsNone(self.match(track, [song | {"singer": singer[1:]}]))
        self.assertIsNone(self.match(track, [song | {"title": song["title"].replace("YUI", "DAI")}]))
