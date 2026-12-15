<?php

namespace App\Support;

use App\Models\MonthlyReport;
use App\Models\Renewal;
use App\Services\Renewals;
use Illuminate\Support\Carbon;
use Illuminate\Support\Str;

/**
 * Words, tiles and drawings for a monthly client report, made from its
 * frozen metrics. Used by the PDF, the admin preview and the client e-mail,
 * so all three say the same thing.
 */
final class MonthlyReportView
{
    /** @param array<string, mixed> $m */
    public function __construct(public readonly MonthlyReport $report, public readonly array $m) {}

    public static function of(MonthlyReport $r): self
    {
        return new self($r, $r->metrics ?? []);
    }

    private function tz(): string
    {
        return Renewals::tz();
    }

    private function date(?string $d, string $format = 'j F'): string
    {
        return $d ? Carbon::parse($d, $this->tz())->format($format) : '';
    }

    private function at(?string $iso, string $format = 'j M, H:i'): string
    {
        return $iso ? Carbon::parse($iso)->setTimezone($this->tz())->format($format) : '';
    }

    public function monthName(): string
    {
        return Carbon::createFromFormat('!Y-m', $this->report->month)->format('F');
    }

    public function monthLabel(): string
    {
        return $this->report->monthLabel();
    }

    public function domain(): string
    {
        return (string) ($this->m['site']['domain'] ?? '');
    }

    /** "1–31 December 2026", "14–31 December 2026" or "1–14 December 2026 (so far)". */
    public function periodText(): string
    {
        $p = $this->m['period'];
        if ($p['from'] > $p['to']) {
            return $this->monthLabel();
        }
        $range = $this->date($p['from'], 'j').'–'.$this->date($p['to'], 'j F Y');

        return $p['partial'] ? "$range (so far)" : $range;
    }

    /** Whether monitoring began during this month. */
    public function startedThisMonth(): bool
    {
        $p = $this->m['period'];

        return ($p['watched_since'] ?? '') > $this->report->month.'-01';
    }

    public static function percent(?float $p): string
    {
        if ($p === null) {
            return '–';
        }
        if ($p >= 100) {
            return '100%';
        }
        // Never round up to 100% when there was downtime.
        $s = number_format(min($p, 99.99), 2);

        return rtrim(rtrim($s, '0'), '.').'%';
    }

    public static function seconds(?int $ms): string
    {
        return $ms === null ? '–' : number_format($ms / 1000, $ms < 10000 ? 2 : 1).' s';
    }

    public static function duration(int $minutes): string
    {
        $plural = fn (int $n, string $w) => $n.' '.$w.($n === 1 ? '' : 's');
        if ($minutes < 60) {
            return $plural(max(1, $minutes), 'minute');
        }
        if ($minutes < 1440) {
            $h = intdiv($minutes, 60);
            $min = $minutes % 60;

            return $plural($h, 'hour').($min ? ' '.$plural($min, 'minute') : '');
        }
        $d = intdiv($minutes, 1440);
        $h = intdiv($minutes % 1440, 60);

        return $plural($d, 'day').($h ? ' '.$plural($h, 'hour') : '');
    }

    /** @return list<array<string, mixed>> */
    public function outages(): array
    {
        return array_values(array_filter($this->m['incidents'] ?? [], fn ($i) => $i['outage']));
    }

    /** The report's opening sentences, in plain words. */
    public function summary(): string
    {
        $u = $this->m['uptime']['percent'] ?? null;
        $p = $this->m['period'];
        if ($u === null) {
            if (! $this->startedThisMonth()) {
                return 'There are no uptime figures for this period: the website was not being checked.';
            }

            return 'We started watching your website on '.$this->date($p['watched_since']).'. '
                .(! empty($p['partial'])
                    ? 'Uptime figures appear once the first full day has been measured.'
                    : 'The first uptime figures will be in next month’s report.');
        }
        $when = match (true) {
            $p['partial'] => 'so far in '.$this->monthName(),
            $this->startedThisMonth() => 'since we started watching it on '.$this->date($p['watched_since']),
            default => 'in '.$this->monthName(),
        };
        $out = ['Your website was online '.self::percent($u)." of the time $when."];

        $outages = $this->outages();
        if (! $outages) {
            $out[] = 'We found no outages.';
        } elseif (count($outages) === 1) {
            $o = $outages[0];
            $sameDay = $o['resolved_at'] && $this->at($o['resolved_at'], 'Y-m-d') === $this->at($o['opened_at'], 'Y-m-d');
            $out[] = 'There was one '.($o['minutes'] < 60 ? 'short ' : '').'outage on '.$this->at($o['opened_at'], 'j F')
                .' ('.self::duration($o['minutes']).')'
                .($o['resolved_at'] ? ($sameDay ? ', fixed the same day.' : ', fixed on '.$this->at($o['resolved_at'], 'j F').'.') : ', still being worked on.');
        } else {
            $longest = collect($outages)->sortByDesc('minutes')->first();
            $out[] = 'There were '.count($outages).' outages, '.self::duration((int) collect($outages)->sum('minutes')).' in total. The longest was on '
                .$this->at($longest['opened_at'], 'j F').' ('.self::duration($longest['minutes']).').';
        }
        $other = count($this->m['incidents'] ?? []) - count($outages);
        if ($other > 0) {
            $out[] = 'We also noted '.($other === 1 ? 'one smaller issue' : "$other smaller issues").', listed on page 2.';
        }

        return implode(' ', $out);
    }

    /** @return list<array{label: string, value: string, unit: string, note: string}> */
    public function tiles(): array
    {
        $u = $this->m['uptime'];
        $r = $this->m['response'];
        $seo = $this->m['seo'] ?? null;
        $outages = $this->outages();
        $change = $seo && $seo['score'] !== null && ($seo['previous'] ?? null) !== null ? $seo['score'] - $seo['previous'] : null;

        return [
            [
                'label' => 'Uptime',
                'value' => self::percent($u['percent']),
                'unit' => '',
                'note' => $u['checks'] > 0 ? number_format($u['checks']).' checks'.($u['interval_seconds'] ? ', every '.self::every($u['interval_seconds']) : '') : 'Not checked yet',
            ],
            [
                'label' => 'Response time',
                'value' => self::seconds($r['p50_ms']),
                'unit' => '',
                'note' => $r['p95_ms'] !== null ? 'Typical. Slowest 5%: '.self::seconds($r['p95_ms']) : 'Typical time to answer',
            ],
            [
                'label' => 'SEO Health',
                'value' => $seo && $seo['score'] !== null ? (string) $seo['score'] : '–',
                'unit' => $seo && $seo['score'] !== null ? '/100' : '',
                'note' => match (true) {
                    $change !== null && $change > 0 => '+'.$change.' since last month',
                    $change !== null && $change < 0 => $change.' since last month',
                    $change === 0 => 'Same as last month',
                    $seo !== null => (string) ($seo['label'] ?? 'First score'),
                    default => 'No new score this month',
                },
            ],
            [
                'label' => 'Incidents',
                'value' => (string) count($this->m['incidents'] ?? []),
                'unit' => '',
                'note' => $outages ? count($outages).' '.(count($outages) === 1 ? 'outage' : 'outages').', '.self::duration((int) collect($outages)->sum('minutes')) : 'No outages',
            ],
        ];
    }

    public static function every(int $seconds): string
    {
        return match (true) {
            $seconds % 3600 === 0 => ($seconds === 3600 ? 'hour' : ($seconds / 3600).' hours'),
            $seconds % 60 === 0 => ($seconds === 60 ? 'minute' : ($seconds / 60).' minutes'),
            default => "$seconds seconds",
        };
    }

    /** Colour class of a day's uptime. */
    public static function tone(?float $p): string
    {
        return match (true) {
            $p === null => 'none',
            $p >= 100 => 'good',
            $p >= 99 => 'fair',
            $p >= 95 => 'warn',
            default => 'bad',
        };
    }

    /**
     * The month as weeks (Monday first) of day cells; null pads the edges.
     *
     * @return list<list<array{day: int, percent: ?float, tone: string, title: string}|null>>
     */
    public function calendar(): array
    {
        $days = $this->m['days'] ?? [];
        if (! $days) {
            return [];
        }
        $lead = Carbon::parse($days[0]['day'])->dayOfWeekIso - 1;
        $cells = array_fill(0, $lead, null);
        foreach ($days as $d) {
            $cells[] = [
                'day' => (int) substr($d['day'], 8, 2),
                'percent' => $d['percent'],
                'tone' => $d['checks'] > 0 ? self::tone($d['percent']) : 'none',
                'title' => $d['checks'] > 0 ? self::percent($d['percent']) : '',
            ];
        }
        while (count($cells) % 7) {
            $cells[] = null;
        }

        return array_chunk($cells, 7);
    }

    /**
     * Response time through the month as an SVG: the typical (median) time
     * each day, and the slowest 5% as a dashed line.
     */
    public function responseChart(int $w = 640, int $h = 172): ?string
    {
        $days = $this->m['days'] ?? [];
        $vals = array_filter(array_merge(array_column($days, 'p50_ms'), array_column($days, 'p95_ms')), fn ($v) => $v !== null);
        if (! $vals) {
            return null;
        }
        $accent = $this->brand()['accent'];
        $left = 44;
        $bottom = 22;
        $top = 8;
        $plotW = $w - $left - 8;
        $plotH = $h - $top - $bottom;
        $max = max($vals) * 1.15;
        $step = self::niceStep($max / 4);
        $max = max($step, ceil($max / $step) * $step);
        $n = count($days);
        $x = fn (int $i) => round($left + ($n > 1 ? $i * $plotW / ($n - 1) : $plotW / 2), 1);
        $y = fn (float $v) => round($top + $plotH - $v / $max * $plotH, 1);

        $svg = '<svg xmlns="http://www.w3.org/2000/svg" width="'.$w.'" height="'.$h.'" viewBox="0 0 '.$w.' '.$h.'">';
        for ($v = 0; $v <= $max + 0.001; $v += $step) {
            $yy = $y($v);
            $svg .= '<line x1="'.$left.'" y1="'.$yy.'" x2="'.($w - 8).'" y2="'.$yy.'" stroke="#e6e2da" stroke-width="1"/>';
            $svg .= '<text x="'.($left - 6).'" y="'.($yy + 3).'" font-size="9" fill="#7a7d83" text-anchor="end" font-family="Helvetica">'.self::axisSeconds($v).'</text>';
        }
        foreach ($days as $i => $d) {
            $dayNo = (int) substr($d['day'], 8, 2);
            if ($dayNo === 1 || $dayNo % 7 === 1) {
                $svg .= '<text x="'.$x($i).'" y="'.($h - 6).'" font-size="9" fill="#7a7d83" text-anchor="middle" font-family="Helvetica">'.$dayNo.'</text>';
            }
        }
        foreach (['p95_ms' => 'stroke="#9a9ca1" stroke-width="1.2" stroke-dasharray="3,3"', 'p50_ms' => 'stroke="'.$accent.'" stroke-width="2"'] as $key => $style) {
            $run = [];
            foreach ($days as $i => $d) {
                if ($d[$key] === null) {
                    $svg .= self::polyline($run, $style);
                    $run = [];

                    continue;
                }
                $run[] = $x($i).','.$y((float) $d[$key]);
            }
            $svg .= self::polyline($run, $style);
        }

        return $svg.'</svg>';
    }

    /** @param list<string> $points */
    private static function polyline(array $points, string $style): string
    {
        if (count($points) === 1) {
            [$px, $py] = explode(',', $points[0]);

            return '<circle cx="'.$px.'" cy="'.$py.'" r="2" fill="#9a9ca1"/>';
        }

        return $points ? '<polyline fill="none" '.$style.' points="'.implode(' ', $points).'"/>' : '';
    }

    private static function niceStep(float $raw): float
    {
        foreach ([50, 100, 200, 250, 500, 1000, 2000, 2500, 5000, 10000, 20000] as $s) {
            if ($raw <= $s) {
                return $s;
            }
        }

        return 50000;
    }

    private static function axisSeconds(float $ms): string
    {
        return $ms == 0 ? '0' : rtrim(rtrim(number_format($ms / 1000, 2), '0'), '.').' s';
    }

    /** The SEO Health score of the last months as bars, oldest first. */
    public function trendChart(int $w = 300, int $h = 120): ?string
    {
        $trend = array_values(array_filter($this->m['trend'] ?? [], fn ($t) => $t['score'] !== null));
        if (count($trend) < 2) {
            return null;
        }
        $accent = $this->brand()['accent'];
        $n = count($trend);
        $gap = 14;
        $barW = min(36, ($w - $gap * ($n + 1)) / $n);
        $plotH = $h - 34;
        $svg = '<svg xmlns="http://www.w3.org/2000/svg" width="'.$w.'" height="'.$h.'" viewBox="0 0 '.$w.' '.$h.'">';
        foreach ($trend as $i => $t) {
            $bh = max(2, round($t['score'] / 100 * $plotH, 1));
            $bx = round($gap + $i * ($barW + $gap), 1);
            $by = round(14 + $plotH - $bh, 1);
            $last = $i === $n - 1;
            $svg .= '<rect x="'.$bx.'" y="'.$by.'" width="'.round($barW, 1).'" height="'.$bh.'" rx="3" fill="'.($last ? $accent : '#d6d2c9').'"/>';
            $svg .= '<text x="'.round($bx + $barW / 2, 1).'" y="'.($by - 4).'" font-size="9" fill="#33363c" text-anchor="middle" font-family="Helvetica">'.$t['score'].'</text>';
            $svg .= '<text x="'.round($bx + $barW / 2, 1).'" y="'.($h - 6).'" font-size="9" fill="#7a7d83" text-anchor="middle" font-family="Helvetica">'.Carbon::createFromFormat('!Y-m', $t['month'])->format('M').'</text>';
        }

        return $svg.'</svg>';
    }

    /** What happened, in plain words, from the engine's incident title. */
    public static function happened(string $title): string
    {
        $map = [
            'Website is down' => 'The website did not answer',
            'Website degraded' => 'The website was slow',
            'TLS certificate is down' => 'Security certificate problem',
            'TLS certificate degraded' => 'Security certificate close to expiry',
            'DNS is down' => 'Domain name lookup failed',
            'DNS changed' => 'Domain name records changed',
            'robots.txt now blocks' => 'robots.txt blocked search engines',
            'robots.txt is down' => 'robots.txt could not be read',
            'robots.txt changed' => 'robots.txt changed',
            'Sitemap is down' => 'Sitemap could not be read',
            'Sitemap degraded' => 'Sitemap had problems',
            'Sitemap changed' => 'Sitemap changed',
            'Form check failed' => 'A form stopped working',
            'Test message failed' => 'A test message got no reply e-mail',
        ];
        foreach ($map as $prefix => $words) {
            if (str_starts_with($title, $prefix)) {
                return $words;
            }
        }

        return $title;
    }

    /** @return list<array{when: string, duration: string, what: string, done: string, outage: bool, minutes: int, sort: string}> */
    public function incidentRows(): array
    {
        return array_map(fn ($i) => [
            'when' => $this->at($i['opened_at']),
            'duration' => self::duration($i['minutes']),
            'what' => self::happened($i['title']),
            'done' => self::done($i['resolution'] ?? null) ?? ($i['resolved_at'] ? 'Back to normal at '.$this->at($i['resolved_at'], 'H:i') : 'Still being worked on'),
            'outage' => $i['outage'],
            'minutes' => (int) $i['minutes'],
            'sort' => $i['opened_at'],
        ], $this->m['incidents'] ?? []);
    }

    /** @return list<array{what: string, label: string, provider: string, date: string, status: string, tone: string}> */
    public function renewalRows(): array
    {
        $asOf = Carbon::parse($this->m['built_at'] ?? now())->setTimezone($this->tz())->startOfDay();

        return array_map(function ($r) use ($asOf) {
            $days = $r['expires_on'] ? (int) $asOf->diffInDays(Carbon::parse($r['expires_on'], $this->tz()), false) : null;
            [$status, $tone] = match (true) {
                $days === null => ['Date not on record', 'none'],
                $days < 0 => ['Expired: renew now', 'bad'],
                $r['auto_renews'] => ['Renews automatically', 'good'],
                $days <= 30 => ['Renew by '.$this->date($r['expires_on'], 'j F'), 'warn'],
                $days <= 60 => ['Renew by '.$this->date($r['expires_on'], 'j F'), 'fair'],
                default => ['Valid', 'good'],
            };

            return [
                'what' => Renewal::KINDS[$r['kind']] ?? ucfirst($r['kind']),
                'label' => (string) ($r['label'] ?? ''),
                'provider' => (string) ($r['provider'] ?? ''),
                'date' => $r['expires_on'] ? $this->date($r['expires_on'], 'j M Y') : '–',
                'status' => $status,
                'tone' => $tone,
            ];
        }, $this->m['renewals'] ?? []);
    }

    /** What is watched and how often, as the report shows it. @return list<array{what: string, how: string, state: string}> */
    public function watchedRows(): array
    {
        $words = [
            'http' => ['Website answers', 'Opens the home page and checks the answer'],
            'ssl' => ['Security certificate', 'Checks the padlock certificate is valid'],
            'dns' => ['Domain name (DNS)', 'Checks the domain points to the right servers'],
            'robots' => ['robots.txt', 'Checks search engines are allowed in'],
            'sitemap' => ['Sitemap', 'Checks the list of pages search engines read'],
        ];
        // Forms have their own section on the same page.
        $watched = array_values(array_filter($this->m['watched'] ?? [], fn ($w) => $w['kind'] !== 'form'));

        return array_map(fn ($w) => [
            'what' => $words[$w['kind']][0] ?? $w['name'],
            'how' => ($words[$w['kind']][1] ?? 'Checked').', every '.self::every((int) $w['interval_seconds']).'.',
            'state' => match ($w['state']) {
                'up' => 'Working',
                'degraded' => 'Needs attention',
                'down' => 'Failing',
                'off' => 'Paused',
                default => 'Not checked yet',
            },
        ], $watched);
    }

    /**
     * Form checks for page 3: each form's passed days out of checked days,
     * and the failed days with their reasons.
     *
     * @return list<array{name: string, page: string, result: string, tone: string, failures: list<string>}>
     */
    public function formRows(): array
    {
        return array_map(function ($f) {
            $checked = (int) $f['days_checked'];
            $passed = (int) $f['days_passed'];

            $test = (bool) ($f['test'] ?? false);
            $unit = $test ? ($checked === 1 ? 'test' : 'tests') : ($checked === 1 ? 'day' : 'days');

            return [
                'name' => (string) $f['name'],
                'page' => preg_replace('~^https?://(www\.)?~', '', rtrim((string) $f['page'], '/')) ?: (string) $f['page'],
                'test' => $test,
                'result' => $checked === 0 ? ($test ? 'No test yet' : 'Not checked yet') : "$passed of $checked $unit passed",
                'tone' => $checked === 0 ? 'none' : ($passed === $checked ? 'good' : ($passed >= $checked - 1 ? 'warn' : 'bad')),
                'failures' => $this->failureLines($f['failures'] ?? [], $test),
            ];
        }, $this->m['forms'] ?? []);
    }

    /**
     * True when renewals, form checks and the watched list would not fit on
     * page 3 together: the form checks then get a page of their own. An
     * estimate in table lines (a renewal or form row is two lines; a long
     * failure reason wraps).
     */
    public function formsOwnPage(): bool
    {
        $forms = $this->formRows();
        if ($forms === []) {
            return false;
        }
        $lines = 2 * count($this->renewalRows()) + count($this->watchedRows());
        foreach ($forms as $f) {
            $wrapped = array_sum(array_map(fn ($l) => max(1, (int) ceil(mb_strlen($l) / 58)), $f['failures']));
            $lines += max(2, $wrapped);
        }

        return $lines > 16;
    }

    /**
     * The first three failed days with their reasons, then how many more.
     *
     * @param  list<array{day: string, note: string|null}>  $failures
     * @return list<string>
     */
    private function failureLines(array $failures, bool $test = false): array
    {
        $lines = array_map(
            fn ($x) => $this->date($x['day'], 'j M').': '.($x['note'] ? self::sentence($x['note']) : 'the check failed.'),
            array_slice($failures, 0, 3),
        );
        if (count($failures) > 3) {
            $more = count($failures) - 3;
            $lines[] = "And $more more ".($test ? ($more === 1 ? 'week' : 'weeks') : ($more === 1 ? 'day' : 'days')).'.';
        }

        return $lines;
    }

    /** "the form is missing a field: phone" → "The form is missing a field: phone." */
    private static function sentence(string $s): string
    {
        $s = Str::ucfirst(trim($s));

        return preg_match('/[.!?]$/', $s) ? $s : "$s.";
    }

    /**
     * The admin's note on how an incident was closed, or null for the engine's
     * own words (it writes "recovered" when the next check passes), which read
     * better as the time it came back.
     */
    public static function done(?string $resolution): ?string
    {
        $r = trim((string) $resolution);
        if ($r === '' || in_array(strtolower($r), ['recovered', 'resolved', 'auto', 'auto_resolved', 'manual'], true)) {
            return null;
        }

        return Str::ucfirst($r);
    }

    /** @return array{name: string, url: string, url_label: string, accent: string} */
    public function brand(): array
    {
        $url = (string) (config('seo.report.brand_url') ?: url('/'));
        $accent = (string) config('seo.report.brand_accent');

        return [
            'name' => (string) (config('seo.report.brand_name') ?: 'SEO Check'),
            'url' => $url,
            'url_label' => (string) preg_replace('/^www\./', '', (string) parse_url($url, PHP_URL_HOST)),
            'accent' => preg_match('/^#[0-9a-f]{6}$/i', $accent) ? $accent : '#f7931a',
        ];
    }

    /** @return array{name: string, email: string, whatsapp: ?string} */
    public function contact(): array
    {
        $wa = preg_replace('/[^0-9+]/', '', (string) config('seo.contact.whatsapp'));

        return [
            'name' => trim((string) config('seo.contact.name')) ?: $this->brand()['name'],
            'email' => (string) config('seo.contact.email'),
            'whatsapp' => $wa !== '' ? (string) config('seo.contact.whatsapp') : null,
        ];
    }
}
