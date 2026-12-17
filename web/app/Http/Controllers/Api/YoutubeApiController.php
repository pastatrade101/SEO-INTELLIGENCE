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
            $key = 'youtube.latest.'.$channel;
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
            $data = [...$data, ...$latest];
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
            $out[$kind] = self::entries($res->body(), $kind === 'shorts', (int) config("services.youtube.$kind", 6));
        }

        return $out;
    }

    /** @return list<array<string, string>> */
    private static function entries(string $xml, bool $short, int $max): array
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
                // a Short's tall cover, a video's wide one (WebP); the 4:3 one is always there if these are not
                'thumb' => "https://i.ytimg.com/vi_webp/$id/".($short ? 'oar2.webp' : 'hq720.webp'),
                'fallback' => "https://i.ytimg.com/vi/$id/hqdefault.jpg",
            ];
            if (count($items) >= $max) {
                break;
            }
        }

        return $items;
    }
}
