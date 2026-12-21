"""Offline consistency checks for the RBP PCM group message examples."""

import json
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

EXAMPLES = Path(__file__).resolve().parent / "examples"


def read(name):
    return json.loads((EXAMPLES / f"{name}.json").read_text(encoding="utf-8"))


def check():
    offer = read("pcm-group-register")
    ack = read("pcm-group-registered")
    p = read("pcm-group-session")
    boundary = read("pcm-group-boundary")
    probe, reply = read("clock")
    endpoint = offer["endpoint"]
    cap = endpoint["capabilities"]
    assert endpoint["bridge_version"] == "1.0.0"
    assert offer["rbp"]["transport"] == ack["rbp"]["transport"] == "pcm_pull"
    assert ack["rbp"]["group"] and ack["rbp"]["negotiated"]
    for key in ("pcm_group_v1 http_pull playback_instance continuous_pcm scheduled_start_v1 "
                "scheduled_queue_v1 group_output_v2 group_output_final_v2 measured_listens_v2 "
                "host_clock_v1 device_clock_v1 programme_clock_v1").split():
        assert cap[key] is True, key
    assert probe["endpoint_id"] == endpoint["id"] == ack["endpoint_id"]
    for key in ("endpoint_id", "core_clock_id", "probe_id", "t1_ns"):
        assert probe[key] == reply[key]
    assert reply["t2_ns"] <= reply["t3_ns"]
    first, plan = p["prepare_start"], p["prepare_response"]
    token, ready, commit = first["start"], p["ready"], p["commit_start"]
    assert token["host_clock_id"] == reply["host_clock_id"] == p["clock"]["host_clock_id"]
    assert token["core_clock_id"] == probe["core_clock_id"]
    assert token["plan_id"] == plan["group_start_id"] != plan["plan_id"]
    assert first["playback_id"] == p["prepare_request"]["playback_id"] == plan["from_playback_id"]
    second = plan["items"][0]
    assert first["playback_id"] != second["playback_id"]
    assert first["stream_epoch"] != second["stream_epoch"]
    for item in (first, second):
        assert "media_path" not in item and "url" not in item
        stream = item["stream"]
        query = parse_qs(urlsplit(stream["path"]).query)
        assert int(query["stream_epoch"][0]) == item["stream_epoch"]
        profile = {k: stream[k] for k in ("rate_hz", "bits", "channels")}
        assert profile in cap["embedded_pcm_v1"]["profiles"]
        for key, field in (("rate", "rate_hz"), ("bits", "bits"), ("channels", "channels")):
            assert int(query[key][0]) == profile[field] == first["stream"][field]
    rate = ready["sample_rate"]
    assert ready["buffered_frames"] >= first["min_buffer_frames"] == (rate * 150 + 999) // 1000
    assert ready["programme_frames_played"] == 0
    for key in ("ready", "commit_start", "released", "cancel_start", "final"):
        assert p[key]["start"] == token and p[key]["zone_id"] == first["zone_id"]
    deadline = commit["deadline_host_ns"]
    gate = p["released"]["gate"]
    assert ready["gate"]["ready_host_ns"] < deadline == gate["deadline_host_ns"]
    assert deadline <= gate["released_host_ns"] < token["expires_host_ns"]
    device, program = p["clock"]["device_clock"], p["clock"]["programme_clock"]
    assert device["epoch"] == program["device_epoch"]
    assert device["counter"] == program["device_counter"]
    assert rate == first["stream"]["rate_hz"] == program["sample_rate"] == device["programme"]["sample_rate"]
    assert (device["device_time_ns"] - deadline) * rate == program["output_frame"] * 10**9
    assert device["programme"]["frames"] == program["output_frame"] == p["final"]["programme_frames_played"]
    assert p["state"]["frames"] == program["source_frames"] == p["final"]["sequence_final"][0]["frames"]
    handoff = boundary["handoff"]
    assert handoff["plan_id"] == plan["plan_id"]
    assert handoff["from_playback_id"] == handoff["ended"][0]["playback_id"] == first["playback_id"]
    assert handoff["current"]["playback_id"] == boundary["ended"]["playback_id"] == second["playback_id"]
    for row in (p["state"], handoff["ended"][0], handoff["current"], boundary["ended"]):
        assert row["frames"] == round(row["position"] * rate)
    print("PASS: registration, clock, PCM profiles, start, progress, cancellation and handoff")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    check()
