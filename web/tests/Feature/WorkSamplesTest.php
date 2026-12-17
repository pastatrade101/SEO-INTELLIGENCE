<?php

namespace Tests\Feature;

use App\Assistant\WorkSamples;
use App\Models\User;
use App\Models\WorkSample;
use App\Support\Mp4;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\UploadedFile;
use Illuminate\Support\Facades\Storage;
use Illuminate\Testing\TestResponse;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/**
 * "Our work" (docs/whatsapp-assistant.md): the owner uploads photos and
 * videos one per request, only what WhatsApp accepts is kept, and WhatsApp
 * fetches each from a public address that a hidden or deleted sample loses.
 */
class WorkSamplesTest extends TestCase
{
    use RefreshDatabase;

    private User $admin;

    protected function setUp(): void
    {
        parent::setUp();
        Storage::fake('local');
        $this->admin = User::factory()->create(['is_admin' => true]);
    }

    private function upload(UploadedFile $file, string $group = 'logo', array $extra = []): TestResponse
    {
        return $this->actingAs($this->admin)->post('/admin/whatsapp/work', ['file' => $file, 'group' => $group, ...$extra], ['Accept' => 'application/json']);
    }

    private static function box(string $type, string $body): string
    {
        return pack('N', 8 + strlen($body)).$type.$body;
    }

    /** A small MP4 with the given codecs: only its boxes, which is all that is read. */
    private static function mp4(string $video = 'avc1', array $audio = ['mp4a'], string $brand = 'isom', int $padding = 64): string
    {
        $track = fn (string $handler, string $codec) => self::box('trak', self::box('tkhd', str_repeat("\0", 84)).self::box('mdia',
            self::box('mdhd', str_repeat("\0", 24))
            .self::box('hdlr', str_repeat("\0", 8).$handler.str_repeat("\0", 13))
            .self::box('minf', self::box('stbl', self::box('stsd', "\0\0\0\0".pack('N', 1).pack('N', 16).$codec.str_repeat("\0", 8))))));
        $tracks = $track('vide', $video).implode('', array_map(fn ($c) => $track('soun', $c), $audio));

        return self::box('ftyp', $brand."\0\0\0\0".$brand.'mp41').self::box('moov', self::box('mvhd', str_repeat("\0", 100)).$tracks)
            .self::box('mdat', str_repeat("\0", $padding));
    }

    /** A file of $head followed by $extra zero bytes, written on disk (not built in memory). */
    private static function padded(string $name, string $head, int $extra): UploadedFile
    {
        $path = (string) tempnam(sys_get_temp_dir(), 'work');
        file_put_contents($path, $head);
        $f = fopen($path, 'r+');
        ftruncate($f, strlen($head) + $extra);
        fclose($f);

        return new UploadedFile($path, $name, null, null, true);
    }

    /** A 1×1 PNG header with the given bit depth (enough for the checks). */
    private static function png(int $bits): string
    {
        $chunk = fn (string $type, string $data) => pack('N', strlen($data)).$type.$data.pack('N', crc32($type.$data));

        return "\x89PNG\r\n\x1a\n".$chunk('IHDR', pack('NNCCCCC', 1, 1, $bits, 2, 0, 0, 0)).$chunk('IEND', '');
    }

    /** A JPEG header in CMYK (four colour channels). */
    private static function cmykJpeg(): string
    {
        $sof = "\x08".pack('nn', 1, 1)."\x04"."\x01\x11\x00"."\x02\x11\x00"."\x03\x11\x00"."\x04\x11\x00";

        return "\xFF\xD8"."\xFF\xE0".pack('n', 16)."JFIF\0\x01\x01\0\0\x01\0\x01\0\0"."\xFF\xC0".pack('n', 2 + strlen($sof)).$sof."\xFF\xD9";
    }

    public function test_the_page_is_for_admins_and_lists_the_groups_in_the_lists_order(): void
    {
        $this->get('/admin/whatsapp/work')->assertRedirect();
        $this->upload(UploadedFile::fake()->image('bakery-logo.jpg', 400, 400))->assertCreated();

        $this->actingAs($this->admin)->get('/admin/whatsapp/work')->assertOk()->assertInertia(fn (Assert $page) => $page
            ->component('Admin/Work')
            ->where('groups', fn ($groups) => collect($groups)->pluck('key')->all() === ['logo', 'flyers', 'social', 'motion', 'kit'])
            ->where('groups.3.title', 'Motion & video ads')
            ->where('samples.0.name', 'bakery-logo.jpg')
            ->where('samples.0.kind', 'image')
            ->where('settings.per_pick', 3)
            ->where('settings.videos', false));

        // The assistant's page links here, with how many there are.
        $this->actingAs($this->admin)->get('/admin/whatsapp')->assertOk()->assertInertia(fn (Assert $page) => $page
            ->where('work.count', 1)->where('work.failing', 0));
    }

    public function test_only_files_whatsapp_accepts_are_kept(): void
    {
        $jpg = $this->upload(UploadedFile::fake()->image('flyer.jpg', 800, 600), 'flyers', ['caption_en' => ' Opening flyer ', 'caption_sw' => 'Kipeperushi'])->assertCreated();
        $sample = WorkSample::sole();
        $this->assertSame(['flyers', 'image', 'image/jpeg', 'Opening flyer', 'Kipeperushi', 1], [$sample->group, $sample->kind, $sample->mime, $sample->caption_en, $sample->caption_sw, $sample->position]);
        Storage::disk('local')->assertExists($sample->path);
        $this->assertSame('work-samples/'.$sample->sha256.'.jpg', $sample->path);
        $this->assertSame($sample->link(), $jpg->json('sample.link'));

        $this->upload(UploadedFile::fake()->image('logo.png', 300, 300))->assertCreated();
        $this->upload(UploadedFile::fake()->createWithContent('reel.mp4', self::mp4()), 'motion')->assertCreated();
        $this->upload(UploadedFile::fake()->createWithContent('silent.mp4', self::mp4(audio: [])), 'motion')->assertCreated();
        $this->assertSame(['image/jpeg', 'image/png', 'video/mp4', 'video/mp4'], WorkSample::orderBy('id')->pluck('mime')->all());
        $this->assertSame('video', WorkSample::where('group', 'motion')->first()->kind);

        $refused = fn (UploadedFile $file, string $says, string $group = 'logo') => $this->assertStringContainsString($says, (string) $this->upload($file, $group)->assertStatus(422)->json('errors.file.0'));
        $refused(UploadedFile::fake()->image('anim.gif', 10, 10), 'JPG or PNG images up to 5 MB');
        $refused(UploadedFile::fake()->createWithContent('doc.pdf', "%PDF-1.4\n%\xe2\xe3\xcf\xd3\n"), 'MP4 videos up to 16 MB');
        $tiny = UploadedFile::fake()->image('tiny.jpg', 50, 50);
        $refused(self::padded('huge.jpg', (string) file_get_contents($tiny->getRealPath()), 5 * 1024 * 1024), 'at most 5 MB');
        $refused(UploadedFile::fake()->createWithContent('print.jpg', self::cmykJpeg()), 'CMYK');
        $refused(UploadedFile::fake()->createWithContent('deep.png', self::png(16)), '8-bit PNG');
        $refused(UploadedFile::fake()->createWithContent('phone.mp4', self::mp4('hvc1')), 'HEVC (H.265)', 'motion');
        $refused(UploadedFile::fake()->createWithContent('opus.mp4', self::mp4(audio: ['Opus'])), 'needs AAC', 'motion');
        $refused(UploadedFile::fake()->createWithContent('two.mp4', self::mp4(audio: ['mp4a', 'mp4a'])), 'one', 'motion');
        $refused(UploadedFile::fake()->createWithContent('clip.mov', self::mp4(brand: 'qt  ')), 'MOV', 'motion');
        $refused(self::padded('long.mp4', self::mp4(padding: 0).pack('N', 8 + 16 * 1024 * 1024).'mdat', 16 * 1024 * 1024), 'at most 16 MB', 'motion');
        // The same file twice.
        $refused(UploadedFile::fake()->image('flyer.jpg', 800, 600), 'already in Our work');
        // No group.
        $this->upload(UploadedFile::fake()->image('x.jpg', 10, 10), 'websites')->assertStatus(422)->assertJsonValidationErrors('group');

        $this->assertSame(4, WorkSample::count());
        $this->assertCount(4, Storage::disk('local')->files(WorkSamples::DIR));
    }

    public function test_reading_mp4_codecs(): void
    {
        $file = tempnam(sys_get_temp_dir(), 'mp4');
        file_put_contents($file, self::mp4('avc1', ['mp4a']));
        $this->assertSame(['video' => ['avc1'], 'audio' => ['mp4a']], Mp4::codecs($file));
        file_put_contents($file, 'not a video at all');
        $this->assertNull(Mp4::codecs($file));
        // A box claiming more than the file holds stops the reading, it does not loop.
        file_put_contents($file, self::box('ftyp', 'isom').pack('N', 999999).'moov');
        $this->assertNull(Mp4::codecs($file));
        unlink($file);
    }

    public function test_whatsapp_fetches_the_file_from_a_public_address_that_hiding_or_deleting_takes_away(): void
    {
        $this->upload(UploadedFile::fake()->image('logo.jpg', 200, 200))->assertCreated();
        $sample = WorkSample::sole();
        $path = parse_url($sample->link(), PHP_URL_PATH);
        $this->assertMatchesRegularExpression('~^/media/work/\d+-[0-9a-f]{16}\.jpg$~', $path);

        auth()->logout();
        $file = $this->get($path)->assertOk()->assertHeader('Content-Type', 'image/jpeg')->assertHeader('Content-Length', (string) $sample->bytes);
        // The file alone: no session cookie.
        $this->assertSame([], $file->headers->getCookies());
        $this->call('HEAD', $path)->assertOk()->assertHeader('Content-Type', 'image/jpeg');
        $this->get("/media/work/{$sample->id}-0000000000000000.jpg")->assertNotFound();
        $this->get("/media/work/{$sample->id}-{$sample->hashPart()}.png")->assertNotFound();

        $this->actingAs($this->admin)->patch("/admin/whatsapp/work/{$sample->id}", ['action' => 'hide'])->assertRedirect();
        auth()->logout();
        $this->get($path)->assertNotFound();
        // The admin still sees it.
        $this->actingAs($this->admin)->get("/admin/whatsapp/work/{$sample->id}/file")->assertOk()->assertHeader('Content-Type', 'image/jpeg');

        $this->actingAs($this->admin)->patch("/admin/whatsapp/work/{$sample->id}", ['action' => 'show'])->assertRedirect();
        $this->actingAs($this->admin)->delete("/admin/whatsapp/work/{$sample->id}")->assertRedirect();
        auth()->logout();
        $this->get($path)->assertNotFound();
        Storage::disk('local')->assertMissing($sample->path);
        $this->assertSame(0, WorkSample::count());
    }

    public function test_pastatrade101_com_lists_the_shown_work_by_kind_then_order(): void
    {
        $make = fn (string $group, int $position, array $more = []) => WorkSample::create([
            'group' => $group, 'kind' => 'image', 'path' => "work-samples/$group$position.jpg", 'name' => "$group$position.jpg",
            'mime' => 'image/jpeg', 'bytes' => 1000, 'sha256' => hash('sha256', "$group$position"), 'position' => $position, 'visible' => true, ...$more,
        ]);
        $kit = $make('kit', 1, ['caption_en' => 'Brand kit for a bakery']);
        $logoLate = $make('logo', 5);
        $logoFirst = $make('logo', 2, ['caption_sw' => 'Logo ya duka']);
        $reel = $make('motion', 3, ['kind' => 'video', 'path' => 'work-samples/m.mp4', 'mime' => 'video/mp4', 'last_failed_at' => now()]);
        $make('flyers', 1, ['visible' => false]);

        $res = $this->getJson('/api/work', ['Origin' => 'https://pastatrade101.com'])->assertOk()
            ->assertHeader('Access-Control-Allow-Origin', '*');
        $this->assertStringContainsString('max-age=300', (string) $res->headers->get('Cache-Control'));
        // the list's order of kinds (logo, flyers, social, motion, kit), then the owner's; hidden work is left out,
        // and videos (and work WhatsApp could not fetch) show on the site all the same
        $this->assertSame([$logoFirst->id, $logoLate->id, $reel->id, $kit->id], $res->json('data.items.*.id'));
        $this->assertSame(['logo', 'motion', 'kit'], $res->json('data.groups.*.key'));
        $this->assertSame([2, 1, 1], $res->json('data.groups.*.count'));
        $this->assertSame(4, $res->json('data.count'));
        $web = WorkSamples::webReady();
        $this->assertSame(['id' => $logoFirst->id, 'group' => 'logo', 'kind' => 'image', 'url' => $logoFirst->link(),
            'thumb' => $web ? $logoFirst->webLink('sm') : null, 'large' => $web ? $logoFirst->webLink('lg') : null,
            'caption' => ['en' => null, 'sw' => 'Logo ya duka']], $res->json('data.items.0'));
        // a video has no web copy
        $this->assertNull($res->json('data.items.2.thumb'));
        $this->assertSame('video', $res->json('data.items.2.kind'));
        // each address is the public file, which needs no sign-in
        $this->assertStringContainsString('/media/work/', $res->json('data.items.3.url'));
    }

    public function test_photos_get_light_webp_copies_for_the_site_and_whatsapp_keeps_the_original(): void
    {
        if (! WorkSamples::webReady()) {
            $this->markTestSkipped('GD with WebP is not installed here.');
        }
        $path = (string) tempnam(sys_get_temp_dir(), 'work');
        $image = imagecreatetruecolor(1500, 1875);
        imagefill($image, 0, 0, imagecolorallocate($image, 240, 130, 30));
        imagejpeg($image, $path, 92);
        imagedestroy($image);
        $this->upload(new UploadedFile($path, 'flyer.jpg', 'image/jpeg', null, true), 'flyers')->assertCreated();
        $sample = WorkSample::sole();

        $size = function (string $url, int $width, string $type = 'image/webp') {
            $res = $this->get(parse_url($url, PHP_URL_PATH))->assertOk()->assertHeader('Content-Type', $type);
            $this->assertSame($width, getimagesize($res->baseResponse->getFile()->getPathname())[0]);
        };
        $size($sample->webLink('sm'), 640);
        // never wider than the original
        $size($sample->webLink('lg'), 1500);
        // WhatsApp's address is still the original JPEG
        $size($sample->link(), 1500, 'image/jpeg');
        // made once, then kept
        Storage::disk('local')->assertExists(["work-samples/web/{$sample->sha256}-sm.webp", "work-samples/web/{$sample->sha256}-lg.webp"]);
        $this->assertSame([$sample->webLink('sm'), $sample->webLink('lg')], [$this->getJson('/api/work')->json('data.items.0.thumb'), $this->getJson('/api/work')->json('data.items.0.large')]);
        // the admin's tiles take the small one
        $this->actingAs($this->admin)->get(route('admin.work.file', [$sample, 'size' => 'sm']))->assertOk()->assertHeader('Content-Type', 'image/webp');
        $this->get('/media/work/'.$sample->id.'-'.$sample->hashPart().'-xl.webp')->assertNotFound();

        $sample->update(['visible' => false]);
        $this->get(parse_url($sample->webLink('sm'), PHP_URL_PATH))->assertNotFound();
        app(WorkSamples::class)->delete($sample);
        Storage::disk('local')->assertMissing(["work-samples/web/{$sample->sha256}-sm.webp", "work-samples/web/{$sample->sha256}-lg.webp", $sample->path]);
    }

    public function test_the_admin_orders_edits_and_clears_failed_samples(): void
    {
        foreach (['a.jpg', 'b.jpg', 'c.jpg'] as $n => $name) {
            $this->upload(UploadedFile::fake()->image($name, 20 + $n, 20))->assertCreated();
        }
        $order = fn (string $group = 'logo') => WorkSample::where('group', $group)->orderBy('position')->pluck('name')->all();
        [$a, $b, $c] = WorkSample::orderBy('id')->get();

        $this->actingAs($this->admin)->patch("/admin/whatsapp/work/$a->id", ['action' => 'down'])->assertRedirect();
        $this->assertSame(['b.jpg', 'a.jpg', 'c.jpg'], $order());
        $this->actingAs($this->admin)->patch("/admin/whatsapp/work/$c->id", ['action' => 'up'])->assertRedirect();
        $this->assertSame(['b.jpg', 'c.jpg', 'a.jpg'], $order());
        // Already first: nothing moves.
        $this->actingAs($this->admin)->patch("/admin/whatsapp/work/$b->id", ['action' => 'up'])->assertRedirect();
        $this->assertSame(['b.jpg', 'c.jpg', 'a.jpg'], $order());

        // Moved to another group: to its end, with new captions.
        $this->upload(UploadedFile::fake()->image('d.jpg', 30, 30), 'social')->assertCreated();
        $this->actingAs($this->admin)->patch("/admin/whatsapp/work/$b->id", ['action' => 'edit', 'group' => 'social', 'caption_en' => 'Gym posts', 'caption_sw' => ''])->assertRedirect();
        $this->assertSame(['d.jpg', 'b.jpg'], $order('social'));
        $this->assertSame(['Gym posts', null], [$b->fresh()->caption_en, $b->fresh()->caption_sw]);

        // WhatsApp could not send it: the admin clears it to try again.
        $c->forceFill(['last_error' => '(#131053) Media upload error', 'last_failed_at' => now()])->save();
        $this->actingAs($this->admin)->get('/admin/whatsapp')->assertInertia(fn (Assert $page) => $page->where('work.failing', 1));
        $this->assertNotContains($c->id, WorkSample::query()->sendable()->pluck('id')->all());
        $this->actingAs($this->admin)->patch("/admin/whatsapp/work/$c->id", ['action' => 'retry'])->assertRedirect();
        $this->assertNull($c->fresh()->last_failed_at);
        $this->assertContains($c->id, WorkSample::query()->sendable()->pluck('id')->all());
    }
}
