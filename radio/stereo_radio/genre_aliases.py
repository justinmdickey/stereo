"""Hand-kept lookup data for the raw-tag -> genre mapping: junk patterns, abbreviations and translations.

Every alias value must be a MusicBrainz genre name (a test checks them against the vendored taxonomy).
Keys are compared after ``genre_taxonomy.fold`` so case, accents and punctuation do not matter.
"""

from __future__ import annotations

import re

# --- stage (a): junk ---

JUNK_EXACT = {
    "other", "others", "unknown", "unknown genre", "none", "n a", "na", "null", "nil", "genre", "genres", "untagged",
    "various", "various genres", "misc", "miscellaneous", "unclassified", "unclassifiable", "not specified", "unspecified",
    "blank", "default", "undefined", "no genre", "uncategorized", "uncategorised", "tbd", "test", "music", "sampler",
    "compilation", "compilations", "mix", "mixed", "other music", "unsorted", "new", "favorites", "favourites", "favorite",
    "best of", "playlist", "radio", "free", "mp3", "downloaded", "stuff",
}
# Substrings (after folding) that mark a tag as not-a-genre.
JUNK_CONTAINS = ("public domain", "www", "http", "mp3", "downloaded from", "rip by", "copyright", "all rights")
_DOMAIN = re.compile(r"\b[\w-]+\.(com|net|org|ru|info|biz|fm|me|tv|io|ua|de|fr|co|uk|us|su|cc|to|ws|xyz)\b", re.I)
_NUMERIC = re.compile(r"^[\s(\[]*\d+[\s)\]]*$")  # "17", "(17)", "[255]", "1994"

# --- stage (b): abbreviations (whole token) ---

TOKEN_EXPAND = {
    "alt": "alternative", "prog": "progressive", "contemp": "contemporary", "inst": "instrumental", "elec": "electronic",
    "hardc": "hardcore", "rnb": "r&b", "dnb": "drum and bass", "hiphop": "hip hop", "ost": "soundtrack",
    "soundtracks": "soundtrack", 
}

# --- stage (b): whole-phrase aliases (variant spellings, abbreviations, translations) -> MusicBrainz genre ---

ALIASES = {
    # abbreviations and variants
    "r b": "r&b", "rhythm and blues": "r&b", "rap": "hip hop", "r and b": "r&b", "rb": "r&b", "rnb soul": "r&b",
    "r b soul": "soul", "rhythm blues": "r&b", "drum n bass": "drum and bass", "drum bass": "drum and bass",
    "d n b": "drum and bass", "dance electronic": "electronic", "electronica": "electronic",
    "electronic": "electronic", "edm": "edm", "hip hop rap": "hip hop",
    "rap hip hop": "hip hop", "hip hop rap music": "hip hop", "rap music": "hip hop", "alt rock": "alternative rock",
    "alternative": "alternative rock", "alternative indie": "alternative rock", "alternative and indie": "alternative rock",
    "indie alternative": "alternative rock", "indie": "indie rock", "indie rock pop": "indie rock",
    "classic rock and roll": "rock and roll", "rock roll": "rock and roll", "rock n roll": "rock and roll",
    "rocknroll": "rock and roll", "pop rock music": "pop rock", "oldies": "pop",
    "country western": "country", "country and western": "country", "c w": "country", "singer songwriter": "singer-songwriter",
    "soundtrack score": "film score", "movie soundtrack": "soundtrack", "movie soundtracks": "soundtrack", "ost": "soundtrack",
    "original soundtrack": "soundtrack", "film music": "film score", "score": "film score", "game soundtrack": "video game music",
    "classic": "classical", "spoken": "spoken word",
    "spoken word comedy": "spoken word", "audio book": "audiobook", "audio books": "audiobook", "audiobooks": "audiobook",
    "reggae ska": "reggae", "world": "world music", "worldbeat": "world music", "world beat": "world music",
    "latin music": "latin", "latino": "latin", "latina": "latin", "j pop": "j-pop", "k pop": "k-pop",
    "folk and country": "folk", "folk world": "folk", "americana roots": "americana", "christian gospel": "gospel",
    "gospel and christian": "gospel", "christian": "contemporary christian", "ccm": "contemporary christian",
    "new age music": "new age", "easy": "easy listening", "triphop": "trip hop",
    "heavy": "heavy metal", "metal music": "heavy metal", "metal": "heavy metal", "punk": "punk rock",
    "hardcore": "hardcore punk", "post hardcore": "post-hardcore", 
    "funk soul": "funk", "soul funk": "funk", "jazz blues": "jazz", "blues jazz": "blues", "bluesrock": "blues rock",
    # translations (French, German, Spanish, Italian, Portuguese, Russian, Japanese)
    "alternatif et inde": "alternative rock", "alternatif indie": "alternative rock", "musique alternative": "alternative rock",
    "rock alternatif": "alternative rock", "musique classique": "classical", "classique": "classical",
    "musique electronique": "electronic", "electronique": "electronic", "musique de film": "film score",
    "bande originale": "soundtrack", "bande originale de film": "soundtrack", "variete francaise": "chanson française",
    "chanson francaise": "chanson française", "musique du monde": "world music", "musiques du monde": "world music",
    "rap francais": "hip hop", "rap hip hop francais": "hip hop", "reggae dub": "reggae", "jazz et blues": "jazz",
    "klassik": "classical", "klassische musik": "classical", "elektronische musik": "electronic",
    "elektro": "electronic", "hoerbuch": "audiobook", "horbuch": "audiobook", "hörspiel": "audiobook",
    "musica clasica": "classical", "musica electronica": "electronic", "musica latina": "latin",
    "musica classica": "classical", "musica elettronica": "electronic", "colonna sonora": "soundtrack",
    "banda sonora": "soundtrack", "trilha sonora": "soundtrack", "musica popular brasileira": "mpb",
    "альтернативная музыка": "alternative rock", "альтернатива": "alternative rock", "альтернативный рок": "alternative rock",
    "рок": "rock", "поп": "pop", "поп музыка": "pop", "эстрада": "pop", "электронная музыка": "electronic",
    "электроника": "electronic", "классическая музыка": "classical", "классика": "classical",
    "хип хоп": "hip hop", "рэп": "hip hop", "рэп и хип хоп": "hip hop", "джаз": "jazz", "блюз": "blues", "метал": "heavy metal",
    "тяжелый метал": "heavy metal", "панк": "punk rock", "панк рок": "punk rock", "шансон": "chanson française", "кантри": "country",
    "фолк": "folk", "народная музыка": "folk", "регги": "reggae", "саундтреки": "soundtrack", "саундтрек": "soundtrack",
    "музыка мира": "world music", "латиноамериканская музыка": "latin", "соул": "soul", "ритм энд блюз": "r&b",
    "ロック": "rock", "ポップス": "pop", "クラシック": "classical", "ジャズ": "jazz", "サウンドトラック": "soundtrack",
}
