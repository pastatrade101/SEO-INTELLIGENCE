<?php

namespace App\Http\Controllers\Api;

use App\Http\Api\Envelope;
use App\Http\Controllers\Controller;
use Illuminate\Http\JsonResponse;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\Http;
use SimpleXMLElement;
use Throwable;

/**
 * Public, no sign-in: the latest Shorts and videos of the owner's YouTube
 * channel (config services.youtube), for the Graphics & motion section of
 * pastatrade101.com. Read from YouTube's public feeds, which need no key:
 * the channel's Shorts list (UUSH…) and its long videos (UULF…). Kept for
 * half an hour; when YouTube does not answer, the last good list stays.
 * A video in services.youtube.hide is left out (it applies at once, as the
 * kept list has every entry of the feeds).
 */
class YoutubeApiController extends Controller
{
    private const FRESH = 1800;

    private const RETRY = 300;

    private const FEEDS = ['shorts' => 'UUSH', 'videos' => 'UULF'];

    public function index(): JsonResponse
    {
        $channel = (string) config('services.youtube.channel_id');
        $data = ['channel' => config('services.youtube.url'), 'shorts' => [], 'videos' => []];
        if (preg_match('/^UC[A-Za-z0-9_-]{22}$/', $channel) === 1) {
            $key = 'youtube.feeds.'.$channel;
            $latest = Cache::get($key);
            if (! is_array($latest)) {
                $latest = self::read($channel);
                if ($latest !== null) {
                    Cache::put($key, $latest, self::FRESH);
                    Cache::forever($key.'.last', $latest);
                } else {
                    // YouTube did not answer: the last good list, and another try in a few minutes
                    $latest = Cache::get($key.'.last') ?? ['shorts' => [], 'videos' => []];
                    Cache::put($key, $latest, self::RETRY);
                }
            }
            $hide = array_map('trim', (array) config('services.youtube.hide', []));
            foreach (array_keys(self::FEEDS) as $kind) {
                $shown = array_filter($latest[$kind] ?? [], fn (array $v) => ! in_array($v['id'], $hide, true));
                $data[$kind] = array_slice(array_values($shown), 0, max(0, (int) config("services.youtube.$kind", 6)));
            }
        }

        return Envelope::ok($data)->header('Cache-Control', 'public, max-age=900');
    }

    /** @return array{shorts: list<array<string, string>>, videos: list<array<string, string>>}|null null when YouTube did not answer */
    private static function read(string $channel): ?array
    {
        $out = [];
        foreach (self::FEEDS as $kind => $prefix) {
            try {
                $res = Http::timeout(8)->accept('application/atom+xml')
                    ->get('https://www.youtube.com/feeds/videos.xml', ['playlist_id' => $prefix.substr($channel, 2)]);
            } catch (Throwable) {
                return null;
            }
            // a channel with no Shorts (or no long videos) has no such list
            if ($res->status() === 404) {
                $out[$kind] = [];

                continue;
            }
            if (! $res->successful()) {
                return null;
            }
            $out[$kind] = self::entries($res->body(), $kind === 'shorts');
        }

        return $out;
    }

    /** @return list<array<string, string>> */
    private static function entries(string $xml, bool $short): array
    {
        try {
            $feed = new SimpleXMLElement($xml, LIBXML_NONET);
        } catch (Throwable) {
            return [];
        }
        $items = [];
        foreach ($feed->entry as $entry) {
            $id = (string) $entry->children('yt', true)->videoId;
            $title = trim((string) $entry->title);
            if (preg_match('/^[A-Za-z0-9_-]{11}$/', $id) !== 1 || $title === '') {
                continue;
            }
            $items[] = [
                'id' => $id,
                'title' => mb_substr($title, 0, 200),
                'published' => substr((string) $entry->published, 0, 10),
                'url' => $short ? "https://www.youtube.com/shorts/$id" : "https://www.youtube.com/watch?v=$id",
                // the cover the owner chose, as WebP: a video's fills the 16:9 image; a Short's stands in its middle,
                // so the site's tall tile, cropped to the middle, shows it whole (YouTube's tall oar images are
                // frames it picked, not the cover). The 4:3 one is always there if this is not.
                'thumb' => "https://i.ytimg.com/vi_webp/$id/".($short ? 'maxresdefault.webp' : 'hq720.webp'),
                'fallback' => "https://i.ytimg.com/vi/$id/hqdefault.jpg",
            ];
        }

        return $items;
    }
}
