<?php

namespace App\Assistant;

use App\Models\WorkSample;
use App\Support\Mp4;
use Illuminate\Http\File;
use Illuminate\Support\Collection;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\Storage;
use Throwable;

/**
 * Pastory's work samples for the WhatsApp assistant (docs/whatsapp-assistant.md):
 * only files WhatsApp accepts go in, and the assistant picks a few to send.
 *
 * WhatsApp fetches each file from its public address when it sends it, so a
 * file it cannot show (wrong format, too big) fails there. That failure is
 * kept on the sample, which is not sent again until Pastory clears it.
 */
final class WorkSamples
{
    public const DISK = 'local';

    public const DIR = 'work-samples';

    public const MAX_IMAGE = 5 * 1024 * 1024;

    public const MAX_VIDEO = 16 * 1024 * 1024;

    public const LIMITS = 'WhatsApp takes JPG or PNG images up to 5 MB, and MP4 videos up to 16 MB with H.264 video and AAC sound.';

    /** Meta's error codes for media WhatsApp could not fetch or show. */
    private const FILE_ERRORS = ['100', '131009', '131051', '131052', '131053'];

    /**
     * The web copies of a photo for pastatrade101.com and the admin: WebP, at
     * most this wide (never wider than the original). The small one fills a
     * tile, the large one the full view. WhatsApp keeps the original, as it
     * takes only JPG and PNG.
     */
    public const WEB_SIZES = ['sm' => 640, 'lg' => 1600];

    /** A photo larger than this many pixels gets no web copy (it would not fit in memory). */
    private const WEB_MAX_PIXELS = 40_000_000;

    /** @return list<string> the groups, in the order of the "What do you need?" list */
    public static function groups(): array
    {
        return array_values((array) config('whatsapp_assistant.steps.brand_need.options', []));
    }

    /**
     * Checks a file and keeps it as a sample at the end of its group.
     *
     * @throws SampleRefused with what to change, in the owner's words
     */
    public function store(string $path, string $name, string $group, ?string $captionEn = null, ?string $captionSw = null): WorkSample
    {
        if (! in_array($group, self::groups(), true)) {
            throw new SampleRefused('Choose what kind of work this is.');
        }
        [$kind, $mime] = self::inspect($path);
        $sha = (string) hash_file('sha256', $path);
        $same = WorkSample::query()->where('sha256', $sha)->first();
        if ($same !== null) {
            throw new SampleRefused("This file is already in Our work ($same->name).");
        }
        $file = $sha.'.'.WorkSample::EXTENSIONS[$mime];
        $disk = Storage::disk(self::DISK);
        if ($disk->putFileAs(self::DIR, new File($path), $file) === false) {
            throw new SampleRefused('The file could not be saved. Try again.');
        }
        try {
            return WorkSample::create([
                'group' => $group,
                'kind' => $kind,
                'path' => self::DIR.'/'.$file,
                'name' => self::cleanName($name),
                'mime' => $mime,
                'bytes' => (int) filesize($path),
                'sha256' => $sha,
                'caption_en' => self::cleanCaption($captionEn),
                'caption_sw' => self::cleanCaption($captionSw),
                'position' => (int) WorkSample::query()->where('group', $group)->max('position') + 1,
                'visible' => true,
            ]);
        } catch (Throwable $e) {
            $disk->delete(self::DIR.'/'.$file);

            throw $e;
        }
    }

    public function delete(WorkSample $sample): void
    {
        $sample->delete();
        if (! WorkSample::query()->where('path', $sample->path)->exists()) {
            Storage::disk(self::DISK)->delete([$sample->path, ...array_map(fn (string $size) => self::webPath($sample, $size), array_keys(self::WEB_SIZES))]);
        }
    }

    /** Web copies can be made here (GD with WebP). */
    public static function webReady(): bool
    {
        return function_exists('imagewebp') && function_exists('imagecreatefromjpeg') && function_exists('imagecreatefrompng');
    }

    private static function webPath(WorkSample $sample, string $size): string
    {
        return self::DIR."/web/{$sample->sha256}-{$size}.webp";
    }

    /**
     * A photo's web copy ('sm' or 'lg'), made the first time it is asked for
     * and kept beside the original. Null for a video, or when it cannot be made.
     */
    public static function web(WorkSample $sample, string $size): ?string
    {
        $max = self::WEB_SIZES[$size] ?? null;
        if ($max === null || $sample->kind !== 'image' || ! self::webReady()) {
            return null;
        }
        $disk = Storage::disk(self::DISK);
        $rel = self::webPath($sample, $size);
        if ($disk->exists($rel)) {
            return $disk->path($rel);
        }
        $source = self::path($sample);
        $info = @getimagesize($source);
        if ($info === false || $info[0] * $info[1] > self::WEB_MAX_PIXELS) {
            return null;
        }
        $image = match ($sample->mime) {
            'image/jpeg' => @imagecreatefromjpeg($source),
            'image/png' => @imagecreatefrompng($source),
            default => false,
        };
        if ($image === false) {
            return null;
        }
        imagepalettetotruecolor($image);
        [$w, $h] = [imagesx($image), imagesy($image)];
        if ($w > $max) {
            // resampled (smooth), keeping a PNG's transparency
            $height = max(1, (int) round($h * $max / $w));
            $scaled = imagecreatetruecolor($max, $height);
            imagealphablending($scaled, false);
            imagefill($scaled, 0, 0, imagecolorallocatealpha($scaled, 0, 0, 0, 127));
            imagecopyresampled($scaled, $image, 0, 0, 0, 0, $max, $height, $w, $h);
            imagedestroy($image);
            $image = $scaled;
        }
        imagealphablending($image, false);
        imagesavealpha($image, true);
        $disk->makeDirectory(self::DIR.'/web');
        $target = $disk->path($rel);
        // written beside it, then moved, so a second request never reads half a file
        $tmp = $target.'.'.bin2hex(random_bytes(4)).'.tmp';
        $ok = imagewebp($image, $tmp, 78);
        imagedestroy($image);
        if (! $ok || ! @rename($tmp, $target)) {
            @unlink($tmp);

            return null;
        }

        return $target;
    }

    public static function path(WorkSample $sample): string
    {
        return Storage::disk(self::DISK)->path($sample->path);
    }

    /**
     * What a file is, if WhatsApp can send it.
     *
     * @return array{0: 'image'|'video', 1: string} kind and content type
     *
     * @throws SampleRefused
     */
    public static function inspect(string $path): array
    {
        $bytes = (int) @filesize($path);
        $mime = (string) (new \finfo(FILEINFO_MIME_TYPE))->file($path);

        if (in_array($mime, ['image/jpeg', 'image/png'], true)) {
            if ($bytes > self::MAX_IMAGE) {
                throw new SampleRefused('Images can be at most 5 MB on WhatsApp, and this one is '.self::size($bytes).'. Export it smaller: a JPG about 2000 px wide is plenty.');
            }
            $info = @getimagesize($path);
            if ($info === false) {
                throw new SampleRefused('This image could not be read. Export it again as a JPG or PNG.');
            }
            if ($mime === 'image/jpeg' && ($info['channels'] ?? 3) === 4) {
                throw new SampleRefused('This JPG uses CMYK colours, which WhatsApp cannot show. Export it again in RGB.');
            }
            if ($mime === 'image/png' && ($info['bits'] ?? 8) > 8) {
                throw new SampleRefused('This PNG uses 16-bit colour, which WhatsApp cannot show. Export it again as an 8-bit PNG.');
            }

            return ['image', $mime];
        }

        if ($mime === 'video/quicktime') {
            throw new SampleRefused('WhatsApp cannot send MOV videos. Export it as an MP4 with H.264 video and AAC sound.');
        }
        if (in_array($mime, ['video/mp4', 'video/x-m4v', 'application/mp4'], true)) {
            if ($bytes > self::MAX_VIDEO) {
                throw new SampleRefused('Videos can be at most 16 MB on WhatsApp, and this one is '.self::size($bytes).'. Export it shorter or at a lower bitrate.');
            }
            $codecs = Mp4::codecs($path);
            if ($codecs === null || $codecs['video'] === []) {
                throw new SampleRefused('No video WhatsApp can play was found in this file. Export it again as an MP4 with H.264 video.');
            }
            foreach ($codecs['video'] as $codec) {
                if (! in_array($codec, ['avc1', 'avc3'], true)) {
                    throw new SampleRefused('This video is '.self::codecName($codec).', and WhatsApp plays only H.264. Export it again with the H.264 codec.');
                }
            }
            if (count($codecs['audio']) > 1) {
                throw new SampleRefused('This video has '.count($codecs['audio']).' sound tracks, and WhatsApp takes one. Export it again with a single AAC sound track.');
            }
            foreach ($codecs['audio'] as $codec) {
                if ($codec !== 'mp4a') {
                    throw new SampleRefused('The sound in this video is '.self::codecName($codec).', and WhatsApp needs AAC. Export it again with AAC sound (or with no sound).');
                }
            }

            return ['video', 'video/mp4'];
        }

        throw new SampleRefused(self::LIMITS.' This file is '.($mime !== '' ? $mime : 'of an unknown type').'.');
    }

    /**
     * The samples to send: from one group, or a mix (the first of each group in
     * the list's order, then the second of each, and so on).
     *
     * @param  list<int>  $exclude  samples this chat already had
     * @return Collection<int, WorkSample>
     */
    public function pick(?string $group, array $exclude, int $max): Collection
    {
        if ($max <= 0) {
            return new Collection;
        }
        $query = WorkSample::query()->sendable()->whereNotIn('id', $exclude)->orderBy('position')->orderBy('id');
        if ($group !== null) {
            return $query->where('group', $group)->limit($max)->get()->toBase();
        }
        $byGroup = $query->limit(200)->get()->groupBy('group');
        $out = new Collection;
        for ($round = 0; $out->count() < $max; $round++) {
            $added = false;
            foreach (self::groups() as $g) {
                $sample = $byGroup->get($g)?->get($round);
                if ($sample !== null && $out->count() < $max) {
                    $out->push($sample);
                    $added = true;
                }
            }
            if (! $added) {
                break;
            }
        }

        return $out;
    }

    /**
     * WhatsApp did not deliver a sample. When the file is the reason (it could
     * not be fetched, read or shown), the sample keeps the error and is not
     * sent again; other reasons (the customer's phone, no credits) are not its fault.
     *
     * @param  array<string, mixed>  $payload  the message that failed
     */
    public static function failed(array $payload, ?string $code, string $why): void
    {
        $sample = WorkSample::fromLink((string) ($payload['link'] ?? ''));
        if ($sample === null || ! self::aboutTheFile($code, $why)) {
            return;
        }
        $sample->forceFill(['last_error' => Script::cut($why, 300), 'last_failed_at' => now()])->save();
        Log::warning('whatsapp assistant: WhatsApp could not send a work sample, it is set aside', ['sample' => $sample->id, 'code' => $code]);
    }

    public static function aboutTheFile(?string $code, string $why): bool
    {
        $code = (string) preg_replace('/\D/', '', (string) $code);
        if (in_array($code, self::FILE_ERRORS, true) || preg_match('/\(#('.implode('|', self::FILE_ERRORS).')\)/', $why) === 1) {
            return true;
        }

        return preg_match('/\b(media|download|unsupported|too large|file size|mime)\b/i', $why) === 1;
    }

    public static function size(int $bytes): string
    {
        return $bytes >= 1024 * 1024 ? round($bytes / 1024 / 1024, 1).' MB' : max(1, (int) round($bytes / 1024)).' KB';
    }

    private static function codecName(string $codec): string
    {
        return match ($codec) {
            'hvc1', 'hev1' => 'HEVC (H.265)',
            'vp09' => 'VP9',
            'av01' => 'AV1',
            'mp4v' => 'MPEG-4 Part 2',
            'ac-3', 'ec-3' => 'Dolby Digital',
            'Opus' => 'Opus',
            '.mp3' => 'MP3',
            default => $codec,
        };
    }

    private static function cleanName(string $name): string
    {
        $name = trim((string) preg_replace('/[\x00-\x1f\x7f]+/u', '', basename(str_replace('\\', '/', $name))));

        return Script::cut($name !== '' ? $name : 'file', 200);
    }

    private static function cleanCaption(?string $caption): ?string
    {
        $caption = trim((string) preg_replace("/\r\n?/", "\n", (string) $caption));

        return $caption !== '' ? Script::cut($caption, 900) : null;
    }
}
