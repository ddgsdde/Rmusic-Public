import unittest
from unittest.mock import patch

from provider import artist_profile, find_artist


class ArtistProfileTest(unittest.TestCase):
    track = {"title": "合唱", "album": "发行", "duration": 210}
    song = {"name": "合唱", "album": {"name": "发行"}, "duration": 210000,
            "artists": [{"name": "甲", "id": 1}, {"name": "乙", "id": 2}]}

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
