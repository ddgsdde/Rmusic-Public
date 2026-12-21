import unittest
from unittest.mock import patch

from provider import artist_profile, find_artist, lyric_lookup


class ArtistProfileTest(unittest.TestCase):
    track = {"title": "合唱", "album": "发行", "duration": 210}
    song = {"name": "合唱", "album": {"name": "发行"}, "duration": 210000,
            "artists": [{"name": "甲", "id": 1}, {"name": "乙", "id": 2}]}

    @patch("provider.request")
    def test_lyrics_accept_self_titled_single_only_for_unique_matching_recording(self, request):
        track = dict(title="在処", album="在処 - Single", artist="MUS1CA", duration=240.476)
        hit = dict(id=4, name="在処", album={"name": "在処"}, artists=[{"name":"MUS1CA"}], duration=240475)
        request.side_effect = [{"result":{"songs":[hit]}}, {"lrc":{"lyric":"[00:01]One"}}]
        self.assertEqual(lyric_lookup({"track":track})["text"], "[00:01]One")
        for songs in [[hit, hit | {"id":5}], [hit | {"duration":245000}],
                      [hit | {"artists":[{"name":"Other"}]}], [hit | {"album":{"name":"在処 (Live)"}}]]:
            request.side_effect = [{"result":{"songs":songs}}]
            self.assertFalse(lyric_lookup({"track":track})["text"])

    def test_exact_recording_links_independent_credits(self):
        self.assertEqual(find_artist([self.song], self.track, "甲"), "1")
        self.assertEqual(find_artist([self.song], self.track, "乙"), "2")
        self.assertIsNone(find_artist([self.song], self.track, "甲 / 乙"))
        ambiguous = self.song | {"artists": [{"name": "甲", "id": 7}]}
        self.assertIsNone(find_artist([self.song, ambiguous], self.track, "甲"))
        self.assertIsNone(find_artist([self.song | {"duration": 110000}], self.track, "甲"))

    @patch("provider.request")
    def test_profile_requires_matching_artist_and_normalizes_image(self, request):
        artist = {"id": 1, "briefDesc": "中文简介", "avatar": "http://p2.music.126.net/artist.jpg"}
        request.side_effect = [{"result": {"songs": [self.song]}}, {"data": {"artist": artist}}]
        result = artist_profile({"track": self.track, "artist_name": "甲"})
        self.assertEqual(result["description"], "中文简介")
        self.assertEqual(result["image_url"], "https://p2.music.126.net/artist.jpg")
        request.side_effect = [{"data": {"artist": artist | {"id": 2}}}]
        self.assertFalse(artist_profile({"artist_id": "1"})["matched"])


if __name__ == "__main__":
    unittest.main()
