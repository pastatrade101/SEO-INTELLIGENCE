<?php

namespace App\Support;

/**
 * Turns the engine's crawl record into what the progress page shows: the
 * current step, a percentage and plain-language details. Every number comes
 * from the crawl record; the percentage is an estimate of progress only.
 */
class ScanProgress
{
    public const STEPS = [
        'connect' => 'Connecting to the website',
        'robots' => 'Reading robots.txt and sitemaps',
        'pages' => 'Checking every page',
        'links' => 'Checking links to other sites and images',
        'analyse' => 'Finding problems and ranking fixes',
    ];

    /**
     * @param  array<string, mixed>  $crawl  the engine's crawl record
     * @param  list<string>  $checkingNow  URLs being fetched right now
     * @return array<string, mixed>
     */
    public static function from(array $crawl, array $checkingNow, string $host): array
    {
        $status = (string) $crawl['status'];
        $stats = is_array($crawl['stats'] ?? null) ? $crawl['stats'] : [];
        $found = (int) $crawl['pages_discovered'];
        $checked = (int) $crawl['pages_crawled'];
        $failed = (int) $crawl['pages_failed'];
        $skipped = (int) $crawl['pages_skipped'];
        $handled = $checked + $failed + $skipped;
        $setupDone = (bool) ($stats['setup_done'] ?? false);
        $pagesDone = $setupDone && $found > 0 && $handled >= $found;
        $analysed = ! empty($crawl['analysis']);

        $step = match (true) {
            $status === 'queued' => 0,
            $status === 'completed' && $analysed => 5,
            $status === 'completed' => 4,
            ! $setupDone => isset($stats['robots_status']) ? 1 : 0,
            ! $pagesDone => 2,
            default => 3,
        };

        $percent = match ($step) {
            0 => 2,
            1 => 5,
            2 => 8 + (int) floor(76 * min(1, $handled / max(1, $found))),
            3 => 86,
            4 => 94,
            default => 100,
        };

        $keys = array_keys(self::STEPS);
        $steps = [];
        foreach ($keys as $i => $key) {
            $state = $i < $step ? 'done' : ($i === $step ? 'current' : 'todo');
            $steps[] = [
                'key' => $key,
                'label' => self::STEPS[$key],
                'state' => $state,
                // Steps not reached yet stay quiet ("0 checked of 1 found" while
                // waiting for a worker reads like a fault).
                'detail' => $state === 'todo' ? null : self::detail($key, $stats, $found, $checked, $failed, $skipped, $host),
            ];
        }

        $state = match ($status) {
            'failed' => 'failed',
            'cancelled' => 'cancelled',
            'paused' => 'paused',
            default => $step === 5 ? 'done' : 'running',
        };

        return [
            'state' => $state,
            'percent' => $percent,
            'headline' => self::headline($state, $step, $handled, $found, $host),
            'steps' => $steps,
            'counts' => [
                'found' => $found,
                'checked' => $checked,
                'failed' => $failed,
                'skipped' => $skipped,
            ],
            'checking_now' => array_values(array_map(
                fn (string $u) => ReportView::path($u, $host),
                $step === 2 ? $checkingNow : []
            )),
            'error' => $state === 'failed' ? self::failure($crawl) : null,
        ];
    }

    /**
     * The progress of a check the visitor stopped: final, whatever the engine
     * still reports for the second it needs to drop the work in flight.
     *
     * @param  array<string, mixed>  $progress
     * @return array<string, mixed>
     */
    public static function stopped(array $progress): array
    {
        $progress['state'] = 'cancelled';
        $progress['headline'] = self::headline('cancelled', 0, 0, 0, '');
        $progress['checking_now'] = [];
        $progress['error'] = null;
        $progress['steps'] = array_map(
            fn (array $s) => $s['state'] === 'current' ? ['state' => 'todo'] + $s : $s,
            $progress['steps']
        );

        return $progress;
    }

    private static function headline(string $state, int $step, int $handled, int $found, string $host): string
    {
        return match ($state) {
            'failed' => 'The check could not finish.',
            'cancelled' => 'The check was stopped.',
            'paused' => 'The check is paused.',
            'done' => 'Done. Opening your results…',
            default => match ($step) {
                0 => "Waiting for a free worker to start checking {$host}…",
                1 => "Reading {$host}'s robots.txt and sitemaps…",
                2 => "Checking pages: $handled of $found found so far.",
                3 => 'All pages checked. Testing links to other sites and images…',
                default => 'Analysing everything that was found…',
            },
        };
    }

    /** @param array<string, mixed> $stats */
    private static function detail(string $key, array $stats, int $found, int $checked, int $failed, int $skipped, string $host): ?string
    {
        switch ($key) {
            case 'connect':
                if (! array_key_exists('http_redirects_to_https', $stats)) {
                    return null;
                }

                return $stats['http_redirects_to_https'] === false
                    ? 'The http:// address does not send visitors to https://.'
                    : 'Secure https:// connection works.';
            case 'robots':
                $parts = [];
                $robots = $stats['robots_status'] ?? null;
                if ($robots !== null) {
                    $parts[] = match ($robots) {
                        'fetched' => 'Found robots.txt',
                        'not_found' => 'No robots.txt (every page may be visited)',
                        default => 'robots.txt answered: '.str_replace('_', ' ', (string) $robots),
                    };
                }
                if (is_array($stats['sitemaps'] ?? null)) {
                    $files = count($stats['sitemaps']);
                    $urls = array_sum(array_map(fn ($s) => (int) ($s['urls'] ?? 0), $stats['sitemaps']));
                    $sitemap = $files === 0
                        ? 'no sitemap found'
                        : sprintf('%d sitemap %s listing %s pages', $files, $files === 1 ? 'file' : 'files', number_format($urls));
                    $parts[] = $parts ? $sitemap : ucfirst($sitemap);
                }

                return $parts ? implode('; ', $parts).'.' : null;
            case 'pages':
                if ($found === 0) {
                    return null;
                }
                $text = number_format($checked).' checked of '.number_format($found).' found';
                if ($failed > 0) {
                    $text .= ', '.number_format($failed).' did not answer';
                }
                if ($skipped > 0) {
                    $text .= ', '.number_format($skipped).' skipped (blocked by robots.txt)';
                }

                return $text.'.';
            default:
                return null;
        }
    }

    /** @param array<string, mixed> $crawl */
    private static function failure(array $crawl): string
    {
        return match ($crawl['stop_reason'] ?? null) {
            'robots_unavailable' => "The website's robots.txt could not be loaded (server error or no answer), so the check stopped, as the robots.txt standard requires. Fix robots.txt and try again.",
            'robots_blocks_start' => "The website's robots.txt does not allow crawlers to visit the start page.",
            default => (string) ($crawl['error'] ?? 'The SEO engine stopped the check. Try again in a minute.'),
        };
    }
}
