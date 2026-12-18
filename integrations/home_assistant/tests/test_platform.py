"""Regression tests for actual HA imports and the compact Core zone view."""

from importlib.util import find_spec
from pathlib import Path
import sys
import unittest
from types import SimpleNamespace
from unittest.mock import AsyncMock, Mock, patch


@unittest.skipUnless(find_spec("homeassistant"), "requires a Home Assistant environment")
class PlatformContract(unittest.IsolatedAsyncioTestCase):
    @classmethod
    def setUpClass(cls):
        with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1]), *sys.path]):
            from custom_components.rmusic import config_flow, media_player

        cls.platform = media_player
        cls.config_flow = config_flow

    def test_config_does_not_reuse_token_in_form(self):
        schema = self.config_flow.schema({"token": "previous-secret"})
        self.assertNotIn("previous-secret", repr(schema.schema))

    async def test_next_uses_queue_length_when_snapshot_has_no_rows(self):
        client = SimpleNamespace(queue=AsyncMock(return_value={"id": "zone"}), base_url="http://localhost")
        coordinator = Mock(client=client)
        coordinator.data = {"zone": {"queue_length": 7, "queue": [], "queue_index": 4}}
        entry = SimpleNamespace(entry_id="fixture", title="Core")
        player = self.platform.RMusicZone(coordinator, entry, "zone")
        await player.async_play_media("music", "local:track", enqueue=self.platform.MediaPlayerEnqueue.NEXT)
        client.queue.assert_awaited_once_with("zone", ["local:track"], append=True, insertion_index=5)
