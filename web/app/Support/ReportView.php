<?php

namespace App\Support;

/**
 * Plain-language view of the engine's website report (report/full JSON) for
 * a site owner: short page paths instead of full URLs, friendly labels,
 * a verdict derived from the numbers, and a glossary of the terms used.
 */
class ReportView
{
    public const SEVERITY = [
        'critical' => 'Urgent',
        'high' => 'Serious',
        'medium' => 'Moderate',
        'low' => 'Minor',
        'info' => 'Note',
    ];

    /** @param array<string, mixed> $r */
    public function __construct(public readonly array $r) {}

    public function host(): string
    {
        return (string) ($this->r['website']['primary_domain'] ?? '');
    }

    // ------------------------------------------------------------ helpers

    /**
     * What to show for a URL: the path for pages of the checked site
     * ("/blog/post"), host and path for other sites.
     */
    public static function path(string $url, string $host): string
    {
        $url = trim($url);
        if (! preg_match('#^https?://([^/?\#]+)(.*)$#i', $url, $m)) {
            return $url;
        }
        $rest = $m[2] === '' ? '/' : $m[2];
        if ($rest[0] !== '/') {
            $rest = '/'.$rest;
        }
        $bare = fn (string $h) => strtolower(preg_replace('/^www\./i', '', $h));

        return $bare($m[1]) === $bare($host) ? $rest : $m[1].$rest;
    }

    public function p(?string $url): string
    {
        return $url === null ? 'Whole site' : self::path($url, $this->host());
    }

    public static function severity(string $s): string
    {
        return self::SEVERITY[$s] ?? 'Note';
    }

    public static function severityClass(string $s): string
    {
        return array_key_exists($s, self::SEVERITY) ? $s : 'info';
    }

    public static function effort(string $e): string
    {
        return match ($e) {
            'low' => 'Quick fix',
            'medium' => 'Some work',
            'high' => 'Bigger job',
            default => ucfirst($e),
        };
    }

    public static function kind(string $c): string
    {
        return match ($c) {
            'error' => 'Confirmed problem',
            'best_practice' => 'Recommended practice',
            'heuristic' => 'Likely problem, check it first',
            'experimental' => 'Idea worth testing',
            default => ucfirst(str_replace('_', ' ', $c)),
        };
    }

    public static function statusClass(string $key): string
    {
        return match ($key) {
            '2xx' => 'Loaded fine',
            '3xx' => 'Redirected elsewhere',
            '4xx' => 'Not found or refused',
            '5xx' => 'Server error',
            'failed' => 'No answer',
            default => $key,
        };
    }

    public static function seconds(?float $ms): string
    {
        if ($ms === null) {
            return '–';
        }

        return $ms < 10000 ? number_format($ms / 1000, 2).' s' : number_format($ms / 1000, 1).' s';
    }

    public static function duration(?int $s): ?string
    {
        if ($s === null) {
            return null;
        }
        if ($s < 60) {
            return "$s seconds";
        }
        if ($s < 3600) {
            return intdiv($s, 60).' min '.($s % 60).' s';
        }

        return intdiv($s, 3600).' h '.intdiv($s % 3600, 60).' min';
    }

    public static function plural(int $n, string $one, string $many): string
    {
        return number_format($n).' '.($n === 1 ? $one : $many);
    }

    // ------------------------------------------------------------ sections

    public function analysed(): bool
    {
        return ($this->r['basis']['crawl'] ?? null) !== null;
    }

    /** @return array{class: string, word: string, lines: list<string>} */
    public function verdict(): array
    {
        $s = $this->r['summary'];
        $o = $s['open_findings'];
        $checked = (int) $s['pages_checked'];
        $share = $s['share_without_serious_issues'];

        [$class, $word] = match (true) {
            ! $this->analysed() => ['none', 'Not checked yet'],
            $o['critical'] > 0 => ['bad', 'Urgent problems found'],
            $o['high'] > 0 && $share !== null && $share < 0.9 => ['bad', 'Needs work'],
            $o['high'] > 0 => ['warn', 'Mostly healthy'],
            $o['medium'] + $o['low'] > 0 => ['good', 'Healthy, with small fixes'],
            default => ['good', 'Healthy'],
        };

        $lines = [];
        if ($this->analysed()) {
            $serious = (int) $s['pages_with_serious_issues'];
            $lines[] = $serious > 0
                ? number_format($serious).' of the '.self::plural($checked, 'page', 'pages').' checked '.($serious === 1 ? 'has' : 'have').' a serious problem.'
                : 'None of the '.self::plural($checked, 'page', 'pages').' checked has a serious problem.';

            $bits = [];
            if ($o['critical'] > 0) {
                $bits[] = number_format($o['critical']).' urgent';
            }
            if ($o['high'] > 0) {
                $bits[] = number_format($o['high']).' serious';
            }
            $smaller = $o['medium'] + $o['low'];
            if ($smaller > 0) {
                $bits[] = number_format($smaller).' smaller';
            }
            if ($bits) {
                $last = array_pop($bits);
                $list = $bits ? implode(', ', $bits).' and '.$last : $last;
                $total = $o['critical'] + $o['high'] + $smaller;
                $line = "$list ".($total === 1 ? 'issue is' : 'issues are').' open';
                $lines[] = $line.($o['info'] > 0 ? ', plus '.self::plural($o['info'], 'note', 'notes').' to review.' : '.');
            }
            $c = $s['changes_since_previous_crawl'];
            if ($c['opened'] + $c['resolved'] + $c['regressed'] > 0) {
                $lines[] = sprintf(
                    'Since the previous check: %s fixed, %s new, %s came back.',
                    number_format($c['resolved']),
                    number_format($c['opened']),
                    number_format($c['regressed'])
                );
            }
        } else {
            $lines[] = (string) $s['headline'];
        }

        return ['class' => $class, 'word' => $word, 'lines' => $lines];
    }

    /** Segments for the open-issues bar, most severe first. @return list<array{key: string, label: string, n: int}> */
    public function severityBar(): array
    {
        $o = $this->r['summary']['open_findings'];
        $out = [];
        foreach (self::SEVERITY as $key => $label) {
            if (($o[$key] ?? 0) > 0) {
                $out[] = ['key' => $key, 'label' => $label, 'n' => (int) $o[$key]];
            }
        }

        return $out;
    }

    /** @return list<array{label: string, value: string, note?: string}> */
    public function facts(): array
    {
        $cov = $this->r['coverage'] ?? null;
        if (! $cov) {
            return [];
        }
        $by = [];
        foreach ($cov['status_classes'] as $b) {
            $by[$b['key']] = (int) $b['count'];
        }
        $broken = ($by['4xx'] ?? 0) + ($by['5xx'] ?? 0) + ($by['failed'] ?? 0);
        $k = $cov['counts'];
        $t = $cov['timing'];

        return [
            ['label' => 'Pages that loaded', 'value' => number_format($k['html_ok'])],
            ['label' => 'Broken pages', 'value' => number_format($broken)],
            ['label' => 'Redirects', 'value' => number_format($by['3xx'] ?? 0)],
            ['label' => 'Typical response time', 'value' => $t['samples'] > 0 ? self::seconds($t['p50_ms']) : '–'],
            ['label' => 'Hidden from search', 'value' => number_format($k['non_indexable'])],
            ['label' => 'Missing from sitemap', 'value' => number_format($k['indexable_not_in_sitemap'])],
        ];
    }

    /** @return list<array<string, mixed>> */
    public function fixes(): array
    {
        return $this->r['action_plan'] ?? [];
    }

    /**
     * Changes grouped by kind and issue, so 300 fixed pages read as one line.
     *
     * @return array{groups: list<array<string, mixed>>, shown: int, total: int}
     */
    public function changes(): array
    {
        $groups = [];
        foreach ($this->r['changes'] ?? [] as $ch) {
            $key = $ch['kind'].'|'.$ch['rule_id'];
            $groups[$key] ??= [
                'kind' => $ch['kind'],
                'label' => match ($ch['kind']) {
                    'opened' => 'New',
                    'resolved' => 'Fixed',
                    'regressed' => 'Came back',
                    default => ucfirst($ch['kind']),
                },
                'title' => $ch['title'],
                'severity' => $ch['severity'],
                'urls' => [],
            ];
            $groups[$key]['urls'][] = $ch['url'];
        }
        $c = $this->r['summary']['changes_since_previous_crawl'];

        return [
            'groups' => array_values($groups),
            'shown' => count($this->r['changes'] ?? []),
            'total' => $c['opened'] + $c['resolved'] + $c['regressed'],
        ];
    }

    /**
     * Health panel for the results page: each measured value next to SEO
     * Check's own target, the way a lab report lists a result beside its
     * reference range. Targets are rules of thumb, not search-engine rules;
     * the response-time targets follow web.dev's TTFB guidance (0.8 s good,
     * 1.8 s poor). A row with no target is shown for information only.
     *
     * @return list<array{key: string, label: string, value: float|int|null, display: string, target: float|int|null, target_label: string, flag: string|null, unit: string}>
     */
    public function panel(): array
    {
        $s = $this->r['summary'];
        $cov = $this->r['coverage'] ?? null;
        $links = $this->r['link_structure'] ?? [];
        $checked = (int) $s['pages_checked'];
        $rows = [];
        $row = function (string $key, string $label, float|int|null $value, string $display, float|int|null $target, string $targetLabel, string $unit = '') use (&$rows): void {
            $flag = null;
            if ($value !== null && $target !== null) {
                $flag = $value > $target ? 'high' : 'ok';
            }
            $rows[] = ['key' => $key, 'label' => $label, 'value' => $value, 'display' => $display, 'target' => $target, 'target_label' => $targetLabel, 'flag' => $flag, 'unit' => $unit];
        };

        if (! $this->analysed() || $checked === 0) {
            return [];
        }
        $serious = (int) $s['pages_with_serious_issues'];
        $row('serious_pages', 'Pages with a serious problem', $serious, number_format($serious).' of '.number_format($checked), 0, 'none');

        if ($cov) {
            $by = [];
            foreach ($cov['status_classes'] as $b) {
                $by[$b['key']] = (int) $b['count'];
            }
            $addresses = max(1, array_sum($by));
            $broken = ($by['4xx'] ?? 0) + ($by['5xx'] ?? 0) + ($by['failed'] ?? 0);
            $row('broken', 'Broken pages', $broken, number_format($broken), 0, 'none');
            $redirectShare = round(($by['3xx'] ?? 0) / $addresses * 100, 1);
            $row('redirects', 'Addresses that redirect', $redirectShare, number_format($redirectShare, 1).' %', 10, 'under 10 %', '%');

            $t = $cov['timing'];
            if ($t['samples'] > 0 && $t['p50_ms'] !== null) {
                $p50 = round($t['p50_ms'] / 1000, 2);
                $row('p50', 'Typical response time', $p50, self::seconds($t['p50_ms']), 0.8, 'under 0.8 s', 's');
            }
            if ($t['samples'] > 0 && $t['p90_ms'] !== null) {
                $p90 = round($t['p90_ms'] / 1000, 2);
                $row('p90', 'Slowest 1 in 10 pages', $p90, self::seconds($t['p90_ms']), 1.8, 'under 1.8 s', 's');
            }
            $k = $cov['counts'];
            $row('not_in_sitemap', 'Missing from the sitemap', (int) $k['indexable_not_in_sitemap'], number_format($k['indexable_not_in_sitemap']), 0, 'none');
            $row('hidden', 'Hidden from search', (int) $k['non_indexable'], number_format($k['non_indexable']), null, 'your choice');
        }
        if (isset($links['orphan_pages'])) {
            $row('orphans', 'No incoming links found in crawled pages', (int) $links['orphan_pages'], number_format($links['orphan_pages']), 0, 'none');
        }
        if (isset($links['deep_pages'])) {
            $row('deep', 'Pages more than 3 clicks deep', (int) $links['deep_pages'], number_format($links['deep_pages']), 0, 'none');
        }

        return $rows;
    }

    /**
     * Terms from the glossary that appear in the given text.
     *
     * @return array<string, string>
     */
    public static function glossary(string $text): array
    {
        $text = strtolower($text);
        $terms = [
            'Indexable' => [['indexable'], 'A page search engines are allowed to show in results: it loads, has no noindex tag and does not name another page as its main version.'],
            'noindex' => [['noindex'], 'A tag that tells search engines not to show a page in results. Right for drafts and thin pages; harmful on pages you want people to find.'],
            'Canonical' => [['canonical'], 'A tag naming the main version of a page. If page A names page B as canonical, search engines show B instead of A.'],
            'hreflang' => [['hreflang'], 'Tags that link the language versions of a page (for example English and German), so search engines show each visitor the right language.'],
            'Redirect' => [['redirect'], 'An address that sends visitors on to another address. 301 means permanent, 302 temporary. Links should point straight at the final address.'],
            'Sitemap' => [['sitemap'], 'A file listing the pages you want search engines to find.'],
            'robots.txt' => [['robots.txt'], 'A file that tells search engine crawlers which parts of the site they must not visit.'],
            'nofollow' => [['nofollow'], 'A marking on a link that asks search engines not to follow it or pass value through it.'],
            'Alt text' => [['alt text', 'alt attribute', 'without alt'], 'A short description of an image, read aloud by screen readers and used by search engines.'],
            'Orphan page' => [['orphan'], 'A page with no incoming link found among the pages checked; other pages or JavaScript may contain links.'],
            'Heading levels' => [['heading'], 'The titles inside a page (H1, H2, H3…). They should go in order, like chapters and sub-chapters.'],
            'HTTP status' => [['http 4', 'http 5', '404', '410'], 'The code a server answers with: 200 means the page loaded, 301 or 302 a redirect, 404 not found, 5xx a server error.'],
            'Query parameters' => [['parameter'], 'The part of an address after "?", such as ?sort=price. Different parameters can make one page appear under many addresses.'],
            'Duplicate content' => [['duplicate'], 'Pages whose text or title is (almost) the same. Search engines usually show only one of them.'],
            'Internal link' => [['internal link'], 'A link from one page of your site to another page of your site.'],
        ];
        $out = [];
        foreach ($terms as $name => [$needles, $definition]) {
            foreach ($needles as $n) {
                if (str_contains($text, $n)) {
                    $out[$name] = $definition;
                    break;
                }
            }
        }

        return $out;
    }
}
