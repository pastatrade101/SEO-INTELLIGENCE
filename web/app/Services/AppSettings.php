<?php

namespace App\Services;

use App\Models\Setting;

/**
 * Settings the owner changes in /admin/settings, stored in the settings
 * table. A setting with no row falls back to config/seo.php, and so to .env.
 * Read once per request.
 */
class AppSettings
{
    /** Shown on the home page while checks are paused and no message is set. */
    public const DEFAULT_PAUSE_MESSAGE = 'New checks are paused for a short while. Please try again later.';

    /** Highest page limit the admin form accepts. */
    public const PAGE_LIMIT_CEILING = 10000;

    /** Longest keep time the admin form accepts, in hours (30 days). */
    public const KEEP_HOURS_CEILING = 720;

    /** The keys the admin form saves. */
    public const KEYS = ['default_page_limit', 'max_page_limit', 'keep_hours', 'checks_paused', 'pause_message'];

    /** @var array<string, mixed>|null */
    private ?array $stored = null;

    /** The page limit a public check gets unless the visitor picks another. */
    public function defaultPageLimit(): int
    {
        $limit = (int) ($this->get('default_page_limit') ?? self::configLimits()[0]);

        return min($limit, $this->maxPageLimit());
    }

    /** The biggest page limit a public check may use. */
    public function maxPageLimit(): int
    {
        return (int) ($this->get('max_page_limit') ?? max(self::configLimits()));
    }

    /**
     * The page limits offered on the public form: the default first, then
     * the configured limits up to the maximum, and the maximum itself.
     *
     * @return list<int>
     */
    public function pageLimits(): array
    {
        $max = $this->maxPageLimit();
        $default = $this->defaultPageLimit();
        $others = collect([...self::configLimits(), $max])
            ->filter(fn (int $n) => $n > 0 && $n <= $max && $n !== $default)
            ->unique()
            ->sort()
            ->values()
            ->all();

        return [$default, ...$others];
    }

    /** Hours a finished check is kept before seo:prune deletes it; 0 keeps checks. */
    public function keepHours(): int
    {
        return (int) ($this->get('keep_hours') ?? config('seo.keep_hours'));
    }

    public function checksPaused(): bool
    {
        return (bool) ($this->get('checks_paused') ?? false);
    }

    /** The message for visitors while new checks are paused, or null when they are not. */
    public function pauseMessage(): ?string
    {
        if (! $this->checksPaused()) {
            return null;
        }
        $message = trim((string) $this->get('pause_message'));

        return $message !== '' ? $message : self::DEFAULT_PAUSE_MESSAGE;
    }

    /**
     * The values the admin form shows, and what each falls back to.
     *
     * @return array{values: array<string, mixed>, fallback: array<string, mixed>, saved: list<string>}
     */
    public function forForm(): array
    {
        return [
            'values' => [
                'default_page_limit' => $this->defaultPageLimit(),
                'max_page_limit' => $this->maxPageLimit(),
                'keep_hours' => $this->keepHours(),
                'checks_paused' => $this->checksPaused(),
                'pause_message' => (string) ($this->get('pause_message') ?? ''),
            ],
            'fallback' => [
                'default_page_limit' => self::configLimits()[0],
                'max_page_limit' => max(self::configLimits()),
                'keep_hours' => (int) config('seo.keep_hours'),
            ],
            'saved' => array_keys($this->all()),
        ];
    }

    /** @param  array<string, mixed>  $values */
    public function save(array $values): void
    {
        foreach (array_intersect_key($values, array_flip(self::KEYS)) as $key => $value) {
            Setting::query()->updateOrCreate(['key' => $key], ['value' => $value]);
        }
        $this->stored = null;
    }

    private function get(string $key): mixed
    {
        return $this->all()[$key] ?? null;
    }

    /** @return array<string, mixed> */
    private function all(): array
    {
        return $this->stored ??= Setting::query()->pluck('value', 'key')->all();
    }

    /** @return non-empty-list<int> */
    private static function configLimits(): array
    {
        $limits = array_values(array_map('intval', (array) config('seo.page_limits')));

        return $limits !== [] ? $limits : [500];
    }
}
