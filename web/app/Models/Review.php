<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Concerns\HasUlids;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Carbon;

/**
 * One client's review link and, once they send it, their review. It shows on
 * pastatrade101.com only after the admin publishes it.
 *
 * @property string $id
 * @property string $code
 * @property string $client_name
 * @property string|null $client_company
 * @property string|null $project
 * @property string|null $email
 * @property string|null $note
 * @property string $status
 * @property string|null $name
 * @property string|null $company
 * @property int|null $rating
 * @property string|null $body
 * @property string|null $language
 * @property bool $consent
 * @property Carbon|null $opened_at
 * @property Carbon|null $submitted_at
 * @property Carbon|null $published_at
 * @property Carbon|null $created_at
 */
class Review extends Model
{
    use HasUlids;

    public const STATUSES = ['new', 'opened', 'submitted', 'published', 'hidden'];

    public const LANGUAGES = ['en' => 'English', 'sw' => 'Kiswahili'];

    /** Unambiguous letters and digits (no 0/O, 1/I/L): read out or typed without mistakes. */
    private const ALPHABET = 'ABCDEFGHJKMNPQRSTUVWXYZ23456789';

    public const CODE_LENGTH = 8;

    /** A review's length: about two or three sentences, so the cards on pastatrade101.com stay one size. */
    public const TEXT_MIN = 60;

    public const TEXT_MAX = 280;

    protected $fillable = [
        'code', 'client_name', 'client_company', 'project', 'email', 'note', 'status',
        'name', 'company', 'rating', 'body', 'language', 'consent',
        'opened_at', 'submitted_at', 'published_at',
    ];

    protected function casts(): array
    {
        return [
            'rating' => 'integer',
            'consent' => 'boolean',
            'opened_at' => 'datetime',
            'submitted_at' => 'datetime',
            'published_at' => 'datetime',
        ];
    }

    public static function newCode(): string
    {
        do {
            $code = '';
            for ($i = 0; $i < self::CODE_LENGTH; $i++) {
                $code .= self::ALPHABET[random_int(0, strlen(self::ALPHABET) - 1)];
            }
        } while (self::where('code', $code)->exists());

        return $code;
    }

    /** The code as a client may type or paste it, or null when it cannot be one. */
    public static function cleanCode(string $code): ?string
    {
        $code = strtoupper(trim($code));

        return preg_match('/^['.self::ALPHABET.']{'.self::CODE_LENGTH.'}$/', $code) ? $code : null;
    }

    public function link(): string
    {
        return rtrim((string) config('seo.reviews.link_base'), '/').'/'.$this->code;
    }

    /** The client can still write or change it: not yet published or hidden. */
    public function open(): bool
    {
        return in_array($this->status, ['new', 'opened', 'submitted'], true);
    }

    public function hasReview(): bool
    {
        return $this->rating !== null && filled($this->body);
    }

    /** "Neema J." → "NJ"; one word → its first two letters. */
    public static function initials(?string $name): string
    {
        $words = preg_split('/\s+/u', trim((string) $name), -1, PREG_SPLIT_NO_EMPTY) ?: [];
        if ($words === []) {
            return '?';
        }
        $letters = count($words) === 1
            ? mb_substr($words[0], 0, 2)
            : mb_substr($words[0], 0, 1).mb_substr($words[count($words) - 1], 0, 1);

        return mb_strtoupper($letters);
    }

    /** As pastatrade101.com shows it: never the private fields. */
    public function publicRow(): array
    {
        return [
            'id' => $this->id,
            'name' => $this->name,
            'company' => $this->company,
            'initials' => self::initials($this->name),
            'rating' => $this->rating,
            'text' => $this->body,
            'language' => $this->language,
            'published_at' => $this->published_at?->toIso8601String(),
        ];
    }
}
