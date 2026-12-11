"""Pydantic request/response models."""

from __future__ import annotations

from typing import Any, Literal

from pydantic import BaseModel, Field, SecretStr


class SubsonicAuth(BaseModel):
    """Subsonic token-auth query params forwarded by the app on every request.

    We never store credentials; only ``u``, ``t`` and ``s`` are used (plus
    optional ``v``/``c`` which we override with our own values).
    """

    u: str
    t: str
    s: str
    v: str | None = None
    c: str | None = None

    def query_params(self) -> dict[str, str]:
        # Force our own protocol version and client name; f=json for parsing.
        return {"u": self.u, "t": self.t, "s": self.s, "v": "1.16.1", "c": "stereo-radio", "f": "json"}


class SourceSeed(BaseModel):
    type: Literal["artist", "album", "playlist"]
    id: str = Field(min_length=1)


class CreateStationRequest(BaseModel):
    seed_song_id: str | None = None
    seed: SourceSeed | None = None
    vibe: str | None = None
    subsonic: SubsonicAuth


class NextRequest(BaseModel):
    count: int = Field(default=5, ge=1, le=50)
    subsonic: SubsonicAuth
    recently_played: list[str] = Field(default_factory=list)


class CallinRequest(BaseModel):
    text: str
    subsonic: SubsonicAuth
    now_playing_id: str | None = None  # the song the listener means by "this"


class CallinResponse(BaseModel):
    reply: str
    vibe: str | None = None
    rules: dict[str, Any]


class FeedbackRequest(BaseModel):
    song_id: str
    action: Literal["played", "skipped", "liked", "disliked"]


class SongItem(BaseModel):
    type: Literal["song"] = "song"
    id: str
    title: str
    artist: str
    album: str | None = None
    coverArt: str | None = None
    durationSec: int | None = None
    reason: str


class DjItem(BaseModel):
    type: Literal["dj"] = "dj"
    id: str
    text: str
    audio_url: str | None = None
    durationSec: int | None = None


NextItem = SongItem | DjItem


class NextResponse(BaseModel):
    items: list[NextItem]


class SourceView(BaseModel):
    type: Literal["artist", "album", "playlist"]
    id: str
    name: str
    home_artists: list[str]
    song_count: int


class StationState(BaseModel):
    station_id: str
    vibe: str | None = None
    title: str | None = None
    source: SourceView | None = None
    rules: dict[str, Any]
    recent_history: list[dict[str, Any]]


class CreateStationResponse(BaseModel):
    station_id: str
    vibe: str | None = None
    title: str | None = None
    source: SourceView | None = None


class DraftLength(BaseModel):
    songs: int | None = Field(default=None, ge=1, le=100)
    minutes: int | None = Field(default=None, ge=5, le=600)


class DraftSeed(BaseModel):
    song_id: str = Field(min_length=1)


class CustomLLM(BaseModel):
    """A user-chosen OpenAI-compatible endpoint, used for one request. The key is a SecretStr so it never shows in a repr."""

    base_url: str = Field(min_length=8, max_length=500, pattern=r"^https?://")
    model: str = Field(min_length=1, max_length=200)
    api_key: SecretStr | None = None


class DraftRequest(BaseModel):
    prompt: str = Field(default="", max_length=500)
    length: DraftLength | None = None
    seed: DraftSeed | None = None
    exclude_ids: list[str] = Field(default_factory=list, max_length=300)
    llm: CustomLLM | None = None
    subsonic: SubsonicAuth


class DraftSong(BaseModel):
    id: str
    title: str
    artist: str
    album: str | None = None
    coverArt: str | None = None
    durationSec: int | None = None
    reason: str = ""


class DraftResponse(BaseModel):
    title: str
    source: Literal["llm", "fallback"]
    warning: str | None = None
    totalSec: int
    songs: list[DraftSong]


class DiscoverRequest(BaseModel):
    """POST /v1/discover/request: send an artist or album (MusicBrainz id) to Lidarr."""

    kind: Literal["artist", "album"]
    mbid: str = Field(pattern=r"^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$")
    name: str | None = Field(default=None, max_length=200)


class DiscoverHide(BaseModel):
    """POST /v1/discover/hide and /unhide: "Not interested" in an artist or an album (name, and artist for an album)."""

    kind: Literal["artist", "album"]
    name: str = Field(min_length=1, max_length=200)
    artist: str | None = Field(default=None, max_length=200)
    mbid: str | None = Field(default=None, pattern=r"^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$")


_MBID = r"^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$"


class RequestOptions(BaseModel):
    """More options on the add sheet; anything left out uses what most of Lidarr's artists use."""

    rootFolderPath: str | None = Field(default=None, max_length=300)
    qualityProfileId: int | None = None
    metadataProfileId: int | None = None


class RequestAlbumRef(BaseModel):
    mbid: str = Field(pattern=_MBID)
    title: str = Field(default="", max_length=300)


class RequestArtistBody(BaseModel):
    """POST /v1/requests/artist. monitor: all (every album), new (only future releases), album (one), pick (several)."""

    mbid: str = Field(pattern=_MBID)
    name: str = Field(default="", max_length=200)
    monitor: Literal["all", "new", "album", "pick"] = "all"
    albums: list[RequestAlbumRef] = Field(default_factory=list, max_length=60)
    options: RequestOptions | None = None


class RequestAlbumBody(BaseModel):
    """POST /v1/requests/album: one album (release group MBID); the artist is looked up when not given."""

    mbid: str = Field(pattern=_MBID)
    title: str = Field(default="", max_length=300)
    artist: str = Field(default="", max_length=200)
    artistMbid: str | None = Field(default=None, pattern=_MBID)
    options: RequestOptions | None = None
