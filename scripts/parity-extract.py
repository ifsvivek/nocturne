#!/usr/bin/env python3
"""Regenerates crates/gateway/tests/data/{jellyfin-routes.tsv,jellyfin-fields.tsv} for the parity test (docs/dev/PARITY.md).

Inputs live outside the repo (clone with `git clone --depth 1`): the stable OpenAPI document and jellyfin-web.
  jellyfin-study/spec/openapi.json  (https://api.jellyfin.org/openapi/jellyfin-openapi-stable.json)
  jellyfin-study/jf-web             (github.com/jellyfin/jellyfin-web)
  jellyfin-study/apiclient          (github.com/jellyfin/jellyfin-apiclient-javascript, optional)
Usage: python3 -I scripts/parity-extract.py ~/.cache/nocturne-build/jellyfin-study
Only route names and field names are extracted (facts about an interface); no source code is copied.
"""
import json, os, re, sys

def shapes(spec_path, out):
    """Strict-shape data: per response schema (and every schema reachable from it) the property types, required and nullable flags. Names and types only.
    Usage: python3 -I scripts/parity-extract.py --shapes path/to/openapi.json"""
    sch = json.load(open(spec_path))["components"]["schemas"]
    def ty(p):
        if "$ref" in p or ("allOf" in p and len(p["allOf"]) == 1):
            n = (p.get("$ref") or p["allOf"][0]["$ref"]).rsplit("/", 1)[1]
            t = sch[n]
            return "obj:" + n if t.get("type", "object") == "object" and "enum" not in t else "string" if t.get("type") == "string" else t.get("type", "object")
        t = p.get("type", "object")
        if t == "array":
            i = ty(p.get("items", {}))
            return "arr:" + i
        return t  # string, integer, number, boolean, object (maps stay unchecked inside)
    roots = ("BaseItemDto", "BaseItemDtoQueryResult", "UserDto", "AuthenticationResult", "SystemInfo", "PublicSystemInfo", "PlaybackInfoResponse", "MediaSourceInfo",
             "MediaStream", "UserItemDataDto", "SessionInfoDto", "NameGuidPair", "ChapterInfo", "ImageInfo", "BrandingOptionsDto", "BaseItemPerson", "TrickplayInfoDto",
             "QuickConnectResult", "UserConfiguration", "UserPolicy", "MediaAttachment", "QueryFiltersLegacy", "QueryFilters", "SearchHintResult", "NameIdPair", "SpecialViewOptionDto")
    todo, seen = [r for r in roots if r in sch], set()
    with open(out, "w") as f:
        f.write("# Jellyfin OpenAPI response shapes: schema, property, type (obj:Name, arr:T, string, integer, number, boolean, object), required (R or -), nullable (N or -). Regenerate with scripts/parity-extract.py --shapes. Names and types only.\n")
        while todo:
            n = todo.pop(0)
            if n in seen: continue
            seen.add(n)
            req = set(sch[n].get("required", []))
            for k, p in sch[n].get("properties", {}).items():
                t = ty(p)
                for r in re.findall(r"obj:(\w+)", t):
                    todo.append(r)
                f.write(f"{n}\t{k}\t{t}\t{'R' if k in req else '-'}\t{'N' if p.get('nullable') else '-'}\n")
    print(len(seen), "schemas")

if sys.argv[1:2] == ["--shapes"]:
    shapes(sys.argv[2], os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "crates", "gateway", "tests", "data", "jellyfin-shapes.tsv"))
    sys.exit(0)

root = os.path.expanduser(sys.argv[1] if len(sys.argv) > 1 else "~/.cache/nocturne-build/jellyfin-study")
out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "crates", "gateway", "tests", "data")
spec = json.load(open(os.path.join(root, "spec", "openapi.json")))

# Tags whose operations an end-user client never calls (administration, plugins, tuner setup): the gateway has no admin routes by design.
ADMIN = {"ApiKey", "Authentication:Keys", "Backup", "Plugin", "Package", "Startup", "ScheduledTask", "Environment", "LibraryStructure",
         "Device", "ItemUpdate", "ItemLookup", "RemoteImage", "Localization", "Configuration", "Activity", "Dashboard", "Channel"}
ADMIN_OPS = {"GetUsers", "UpdateUser", "DeleteUser", "UpdateUserPolicy", "CreateUserByName", "UpdateUserPassword", "UpdateUserConfiguration",
             "GetKeys", "CreateKey", "RevokeKey", "GetLogEntries", "GetConfiguration", "UpdateConfiguration", "UpdateNamedConfiguration", "UpdateBrandingConfiguration", "GetDefaultMetadataOptions", "GetServerLogs", "GetLogFile",
             "RestartApplication", "ShutdownApplication", "GetSystemStorage", "RefreshLibrary", "PostUpdatedMedia",
             "PostAddedMovies", "PostUpdatedMovies", "PostAddedSeries", "PostUpdatedSeries", "GetPhysicalPaths", "DeleteItems", "DeleteItem",
             "UploadSubtitle", "DeleteSubtitle", "SearchRemoteSubtitles", "DownloadRemoteSubtitles", "GetRemoteSubtitles", "UploadCustomSplashscreen", "DeleteCustomSplashscreen", "GetSplashscreen", "SetItemImage", "SetItemImageByIndex",
             "DeleteItemImage", "DeleteItemImageByIndex", "UpdateItemImageIndex", "PostUserImage", "DeleteUserImage", "MergeVersions",
             "DeleteAlternateSources", "RefreshItem", "GetLibraryOptionsInfo", "GetPasswordResetProviders", "GetAuthProviders", "ForgotPassword",
             "ForgotPasswordPin", "GetPlaylistUsers", "GetPlaylistUser", "UpdatePlaylistUser", "RemoveUserFromPlaylist", "AddUserToSession",
             "RemoveUserFromSession", "SendSystemCommand", "SearchRemoteLyrics", "DownloadRemoteLyrics", "UploadLyrics", "DeleteLyrics", "GetRemoteLyrics"}

# Ops in an admin tag that the user app itself calls (display and subtitle settings, ASS fonts, playback settings): checked by hand in jellyfin-web.
USER_APP = {"GetEndpointInfo", "UpdateUserConfiguration", "GetFallbackFontList", "GetFallbackFont", "GetNamedConfiguration", "GetCultures", "GetSystemInfo"}
# Names too generic to prove a call by themselves (the path match from the legacy client covers real use).
NOT_EVIDENCE = {"Play", "GetItem"}

# What jellyfin-web's own SDK calls cover is derived from its source (operation names). Native clients (Android and Android TV app, Findroid, Swiftfin, Infuse-like players) are not cloned: this curated list is from their public behaviour and may need extending.
NATIVE = """GetPublicSystemInfo GetPublicUsers AuthenticateUserByName AuthenticateWithQuickConnect InitiateQuickConnect GetQuickConnectState
GetQuickConnectEnabled GetCurrentUser GetUserById GetUserViews GetItems GetItem GetLatestMedia GetResumeItems GetNextUp GetSeasons GetEpisodes
GetSimilarItems GetGenres GetStudios GetPersons GetPerson GetArtists GetAlbumArtists GetSearchHints GetPlaybackInfo GetPostedPlaybackInfo
GetItemImage GetItemImageByIndex GetItemImage2 GetVideoStream GetVideoStreamByContainer GetAudioStream GetAudioStreamByContainer
GetUniversalAudioStream GetSubtitle GetSubtitleWithTicks GetSubtitlePlaylist GetAttachment GetTrickplayTileImage GetTrickplayHlsPlaylist
GetItemSegments ReportPlaybackStart ReportPlaybackProgress ReportPlaybackStopped PingPlaybackSession MarkPlayedItem MarkUnplayedItem
MarkFavoriteItem UnmarkFavoriteItem GetSpecialFeatures GetLocalTrailers GetIntros GetThemeMedia GetDisplayPreferences
UpdateDisplayPreferences PostCapabilities PostFullCapabilities ReportSessionEnded GetSessions CreatePlaylist AddItemToPlaylist
RemoveItemFromPlaylist GetPlaylistItems GetPlaylist MoveItem CreateCollection AddToCollection RemoveFromCollection GetBitrateTestBytes
LogFile GetQueryFilters GetQueryFiltersLegacy GetInstantMixFromItem GetDownload GetBrandingOptions GetMovieRecommendations GetSuggestions
GetItemCounts GetUpcomingEpisodes GetLyrics GetYears GetMusicGenres GetMusicGenre GetGenre GetStudio GetArtistByName GetItemUserData
UpdateItemUserData UpdateUserItemRating DeleteUserItemRating GetMediaFolders GetRootFolder GetAncestors GetItemCollections GetPingSystem
PostPingSystem GetSystemInfo GetUtcTime GetUserImage GetPersonImage GetStudioImage GetGenreImage GetMusicGenreImage GetArtistImage
SyncPlayGetGroups SyncPlayCreateGroup SyncPlayJoinGroup SyncPlayLeaveGroup SyncPlayReady SyncPlayPause SyncPlayUnpause SyncPlaySeek
SyncPlayBuffering SyncPlayPing SyncPlayStop GetTrailers SendFullGeneralCommand SendGeneralCommand Play SendPlaystateCommand
SendMessageCommand OpenLiveStream CloseLiveStream GetFile GetAdditionalPart GetThemeSongs GetThemeVideos""".split()

# Routes real clients use that the OpenAPI document does not list (checked against a real server: docs/dev/GATEWAY_PLAN.md V6) plus legacy per-user forms of jellyfin-apiclient. Method ANY: only the path is checked.
LEGACY = [
    ("Users/{userId}/Items", "web native"), ("Users/{userId}/Items/{itemId}", "web native"), ("Users/{userId}/Items/Resume", "web native"),
    ("Users/{userId}/Items/Latest", "web native"), ("Users/{userId}/Views", "web native"), ("Users/{userId}/Items/Root", "web"),
    ("Users/{userId}/Items/{itemId}/Intros", "web"), ("Users/{userId}/Items/{itemId}/LocalTrailers", "web"),
    ("Users/{userId}/Items/{itemId}/SpecialFeatures", "web"), ("POST Users/{userId}/FavoriteItems/{itemId}", "web native"),
    ("POST Users/{userId}/PlayedItems/{itemId}", "web native"), ("POST Users/{userId}/Items/{itemId}/Rating", "web"),
    ("Users/{userId}/Images/{imageType}", "web native"), ("Videos/{itemId}/master.m3u8", "web native"), ("Videos/{itemId}/main.m3u8", "web native"),
    ("Audio/{itemId}/master.m3u8", "native"), ("Videos/{itemId}/live.m3u8", "native"), ("Videos/{itemId}/hls1/{playlistId}/{segmentId}.{container}", "web native"),
    ("DELETE Videos/ActiveEncodings", "web"), ("POST Videos/{itemId}/Subtitles", "web"), ("socket", "web native"), ("System/Info/Public", "web native"),
    ("Items/{itemId}/Images/{imageType}/{imageIndex}/{tag}/{format}/{maxWidth}/{maxHeight}/{percentPlayed}/{unplayedCount}", "web native"),
]

def lower(s): return s[0].lower() + s[1:]
web = {"app": [], "dash": []}
for d, _, fs in os.walk(os.path.join(root, "jf-web", "src")):
    for f in fs:
        if f.endswith((".js", ".ts", ".tsx", ".jsx")):
            k = "dash" if ("/apps/dashboard" in d or "/apps/wizard" in d) else "app"
            web[k].append(open(os.path.join(d, f), errors="ignore").read())
web = {k: "\n".join(v) for k, v in web.items()}
# The older jellyfin-apiclient (a separate dependency of jellyfin-web) builds URLs by hand: its path literals count as web use too.
api_paths = set()
ac = os.path.join(root, "apiclient", "src", "apiClient.js")
if os.path.exists(ac):
    for u in re.findall(r"getUrl\(\s*[\"'`]([^\"'`?]+)", open(ac, errors="ignore").read()):
        api_paths.add(re.sub(r"\$\{[^}]*\}", "{}", u).strip("/").lower())

def norm(p): return re.sub(r"\{[^}]*\}", "{}", p).strip("/").lower()

rows = []
for p, v in spec["paths"].items():
    for m, o in v.items():
        if m not in ("get", "post", "put", "delete", "head"): continue
        oid, tag = o["operationId"], o["tags"][0]
        w = (oid not in NOT_EVIDENCE and bool(re.search(r"\." + lower(oid) + r"\b", web["app"]))) or (m != "head" and norm(p) in api_paths and tag not in ADMIN)
        n = oid in NATIVE
        if oid.startswith("Head"): n = oid[4:] in NATIVE or ("Get" + oid[4:]) in NATIVE; w = False
        cls = "livetv" if tag == "LiveTv" else "admin" if ((tag in ADMIN or oid in ADMIN_OPS) and oid not in USER_APP) else "client"
        who = "+".join(x for x, f in (("web", w), ("native", n)) if f) or "-"
        if oid in USER_APP and not w: w = True
        if cls == "client" and who == "-": cls = "other"
        rows.append((m.upper(), p, oid, tag, cls, who))
for p, who in LEGACY:
    verb, _, path = p.rpartition(" ")
    rows.append((verb or "ANY", "/" + path, "legacy", "Legacy", "client", who.replace(" ", "+")))
os.makedirs(out, exist_ok=True)
with open(os.path.join(out, "jellyfin-routes.tsv"), "w") as f:
    f.write("# Jellyfin 12.4.0 stable OpenAPI: method, path, operationId, tag, class, clients. Regenerate with scripts/parity-extract.py. Route names only.\n")
    for r in sorted(rows, key=lambda r: (r[4], r[3], r[1], r[0])): f.write("\t".join(r) + "\n")

schemas = spec["components"]["schemas"]
with open(os.path.join(out, "jellyfin-fields.tsv"), "w") as f:
    f.write("# schema, property name. Field names of the response types clients read. Regenerate with scripts/parity-extract.py.\n")
    for s in ("BaseItemDto", "MediaSourceInfo", "MediaStream", "UserItemDataDto", "UserDto", "SessionInfoDto", "AuthenticationResult", "ChapterInfo", "BaseItemPerson", "NameGuidPair", "TrickplayInfoDto", "PlaybackInfoResponse"):
        for k in schemas[s]["properties"]: f.write(f"{s}\t{k}\n")
    for v in schemas["ItemFields"]["enum"]: f.write(f"ItemFields\t{v}\n")
print(len(rows), "rows")
