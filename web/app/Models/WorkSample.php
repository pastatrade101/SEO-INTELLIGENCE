<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;

/**
 * One of Pastory's designs the WhatsApp assistant can send (a photo or a
 * video), in a group that matches a "What do you need?" option.
 *
 * Its public address carries part of the file's hash, so a new file always
 * gets a new address (WhatsApp and phones cache by address).
 */
class WorkSample extends Model
{
    public const EXTENSIONS = ['image/jpeg' => 'jpg', 'image/png' => 'png', 'video/mp4' => 'mp4'];

    protected $guarded = ['id'];

    protected function casts(): array
    {
        return ['bytes' => 'integer', 'position' => 'integer', 'visible' => 'boolean', 'last_failed_at' => 'datetime'];
    }

    public function extension(): string
    {
        return self::EXTENSIONS[$this->mime] ?? 'bin';
    }

    /** The first 16 characters of the file's SHA-256, in its public address. */
    public function hashPart(): string
    {
        return substr((string) $this->sha256, 0, 16);
    }

    /** The address WhatsApp fetches the file from (no sign-in, no expiry). */
    public function link(): string
    {
        return route('work.file', ['file' => $this->id.'-'.$this->hashPart().'.'.$this->extension()]);
    }

    /** The address of a photo's web copy ('sm' or 'lg', WebP; see WorkSamples::web). */
    public function webLink(string $size): string
    {
        return route('work.file', ['file' => $this->id.'-'.$this->hashPart().'-'.$size.'.webp']);
    }

    /** The sample a link points at, if it is one of ours. */
    public static function fromLink(string $link): ?self
    {
        $path = (string) parse_url($link, PHP_URL_PATH);
        if (preg_match('~/media/work/(\d{1,18})-([0-9a-f]{16})\.(jpg|png|mp4)$~', $path, $m) !== 1) {
            return null;
        }
        $sample = self::find((int) $m[1]);

        return $sample !== null && $sample->hashPart() === $m[2] ? $sample : null;
    }

    /** The caption in the chat's language, else the English one, else none. */
    public function caption(string $lang): ?string
    {
        $text = $lang === 'sw' ? ($this->caption_sw ?: $this->caption_en) : ($this->caption_en ?: $this->caption_sw);

        return filled($text) ? trim((string) $text) : null;
    }

    /**
     * Samples the assistant may send: shown, not failed, and a photo (videos
     * only once Connect can send them, WHATSAPP_ASSISTANT_VIDEOS).
     *
     * @param  Builder<self>  $query
     */
    public function scopeSendable(Builder $query): void
    {
        $query->where('visible', true)->whereNull('last_failed_at');
        if (! config('whatsapp_assistant.samples_videos')) {
            $query->where('kind', 'image');
        }
    }
}
