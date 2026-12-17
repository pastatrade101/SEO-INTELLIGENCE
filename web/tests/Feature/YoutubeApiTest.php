<?php

namespace Tests\Feature;

use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\Http;
use Tests\TestCase;

class YoutubeApiTest extends TestCase
{
    use RefreshDatabase;

    private const CHANNEL = 'UCaaaaaaaaaaaaaaaaaaaaaa';

    protected function setUp(): void
    {
        parent::setUp();
        config(['services.youtube.channel_id' => self::CHANNEL, 'services.youtube.shorts' => 2, 'services.youtube.videos' => 2, 'services.youtube.hide' => []]);
    }

    private static function feed(array $entries): string
    {
        $xml = '<?xml version="1.0" encoding="UTF-8"?><feed xmlns:yt="http://www.youtube.com/xml/schemas/2015" xmlns="http://www.w3.org/2005/Atom"><title>Uploads</title>';
        foreach ($entries as [$id, $title, $date]) {
            $xml .= "<entry><id>yt:video:$id</id><yt:videoId>$id</yt:videoId><title>".htmlspecialchars($title)."</title><published>{$date}T10:00:00+00:00</published></entry>";
        }

        return $xml.'</feed>';
    }

    private function fakeFeeds(): void
    {
        Http::fake([
            '*playlist_id=UUSH*' => Http::response(self::feed([
                ['AAAAAAAAAAA', 'Newest Short', '2026-11-20'], ['bad id', 'Skipped', '2026-11-19'],
                ['BBBBBBBBBBB', 'Second Short & more', '2026-11-18'], ['CCCCCCCCCCC', 'Over the limit', '2026-11-17'],
            ])),
            '*playlist_id=UULF*' => Http::response(self::feed([['DDDDDDDDDDD', 'A long video', '2026-11-18']])),
        ]);
    }

    public function test_pastatrade101_com_gets_the_latest_shorts_and_videos(): void
    {
        $this->fakeFeeds();

        $res = $this->getJson('/api/youtube', ['Origin' => 'https://pastatrade101.com'])->assertOk()
            ->assertHeader('Access-Control-Allow-Origin', '*');
        $this->assertStringContainsString('max-age=900', (string) $res->headers->get('Cache-Control'));
        $this->assertSame([
            ['id' => 'AAAAAAAAAAA', 'title' => 'Newest Short', 'published' => '2026-11-20', 'url' => 'https://www.youtube.com/shorts/AAAAAAAAAAA',
                'thumb' => 'https://i.ytimg.com/vi_webp/AAAAAAAAAAA/maxresdefault.webp', 'fallback' => 'https://i.ytimg.com/vi/AAAAAAAAAAA/hqdefault.jpg'],
            ['id' => 'BBBBBBBBBBB', 'title' => 'Second Short & more', 'published' => '2026-11-18', 'url' => 'https://www.youtube.com/shorts/BBBBBBBBBBB',
                'thumb' => 'https://i.ytimg.com/vi_webp/BBBBBBBBBBB/maxresdefault.webp', 'fallback' => 'https://i.ytimg.com/vi/BBBBBBBBBBB/hqdefault.jpg'],
        ], $res->json('data.shorts'));
        $this->assertSame('https://www.youtube.com/watch?v=DDDDDDDDDDD', $res->json('data.videos.0.url'));
        $this->assertSame('https://i.ytimg.com/vi_webp/DDDDDDDDDDD/hq720.webp', $res->json('data.videos.0.thumb'));
        $this->assertSame('https://www.youtube.com/@pastatrade101', $res->json('data.channel'));
        Http::assertSent(fn (Request $r) => str_contains($r->url(), 'playlist_id=UUSH'.substr(self::CHANNEL, 2)));

        // kept: a second visit asks YouTube nothing
        $this->getJson('/api/youtube')->assertOk();
        Http::assertSentCount(2);
    }

    public function test_the_last_good_list_stays_when_youtube_does_not_answer(): void
    {
        $this->fakeFeeds();
        $this->getJson('/api/youtube')->assertOk();
        Cache::forget('youtube.feeds.'.self::CHANNEL);

        Http::fake(['*' => Http::response('', 500)]);
        $this->assertSame('Newest Short', $this->getJson('/api/youtube')->assertOk()->json('data.shorts.0.title'));
    }

    public function test_a_hidden_video_is_left_out_and_the_next_one_takes_its_place(): void
    {
        $this->fakeFeeds();
        $this->getJson('/api/youtube')->assertOk();

        config(['services.youtube.hide' => ['AAAAAAAAAAA']]);
        $this->assertSame(['BBBBBBBBBBB', 'CCCCCCCCCCC'], array_column($this->getJson('/api/youtube')->assertOk()->json('data.shorts'), 'id'));
        // from the kept list: YouTube is not asked again
        Http::assertSentCount(2);
    }

    public function test_a_channel_without_shorts_lists_its_videos(): void
    {
        Http::fake([
            '*playlist_id=UUSH*' => Http::response('', 404),
            '*playlist_id=UULF*' => Http::response(self::feed([['DDDDDDDDDDD', 'A long video', '2026-11-18']])),
        ]);

        $res = $this->getJson('/api/youtube')->assertOk();
        $this->assertSame([], $res->json('data.shorts'));
        $this->assertSame('A long video', $res->json('data.videos.0.title'));
    }
}
