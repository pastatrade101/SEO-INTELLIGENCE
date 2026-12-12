@extends('layouts.app')

@section('content')
    <h1 class="home-title">Check any website's technical SEO</h1>
    <p class="home-lead">Type an address. We visit every page the way a search engine does, then tell you in plain words what's wrong and what to fix first.</p>

    <form method="post" action="{{ route('scans.start') }}" class="scan-form" data-scan-form>
        @csrf
        <label class="sr-only" for="url">Website address</label>
        <input id="url" name="url" type="text" inputmode="url" autocomplete="url" autocapitalize="off" spellcheck="false"
               class="field" placeholder="example.com" value="{{ old('url') }}" required autofocus
               @error('url') aria-invalid="true" aria-describedby="url-error" @enderror>
        <label class="sr-only" for="max_pages">How many pages to check</label>
        <select id="max_pages" name="max_pages" class="select" title="How many pages to check at most">
            @foreach ($limits as $n)
                <option value="{{ $n }}" @selected((int) old('max_pages', $limits[0]) === $n)>Up to {{ number_format($n) }} pages</option>
            @endforeach
        </select>
        <button type="submit" class="btn btn-primary" data-submit>Start check</button>
    </form>
    @error('url')
        <p id="url-error" class="error-text" role="alert">{{ $message }}</p>
    @enderror
    <p class="form-note">Only public websites. The check follows the site's robots.txt and visits pages gently, a couple at a time.</p>

    <ul class="checks" aria-label="What is checked">
        <li><b>Broken pages and links</b>, inside the site and to other sites</li>
        <li><b>Redirects</b> and links that take a detour</li>
        <li><b>Titles and descriptions</b>: missing, too long or repeated</li>
        <li><b>Hidden pages</b>: noindex tags and pages pointing elsewhere</li>
        <li><b>Language versions</b> and how they link to each other</li>
        <li><b>Sitemaps and robots.txt</b></li>
        <li><b>Headings, images and accessibility basics</b></li>
        <li><b>Response time</b> of every page</li>
    </ul>

    <h2 class="section-title" id="recent">Recent checks</h2>
    @if ($recent->isEmpty())
        <p class="section-lead">Nothing checked yet. Your checks will appear here.</p>
    @else
        <div class="table-wrap">
            <table class="tbl">
                <thead>
                    <tr><th>Website</th><th>Result</th><th class="n">Pages</th><th class="n">Serious issues</th><th class="n">Started</th></tr>
                </thead>
                <tbody>
                    @foreach ($recent as $s)
                        <tr class="rowlink">
                            <td><a href="{{ route('scans.show', $s) }}" class="mono">{{ $s->host }}</a></td>
                            <td>
                                @switch($s->status)
                                    @case('running') <span class="vtag">Checking now…</span> @break
                                    @case('failed') <span class="vtag bad">Could not finish</span> @break
                                    @case('cancelled') <span class="vtag">Stopped</span> @break
                                    @default
                                        @php($cls = match ($s->verdict) { 'Healthy', 'Healthy, with small fixes' => 'good', 'Mostly healthy' => 'warn', null => '', default => 'bad' })
                                        <span class="vtag {{ $cls }}">{{ $s->verdict ?? 'Done' }}</span>
                                @endswitch
                            </td>
                            <td class="n">{{ $s->pages_checked !== null ? number_format($s->pages_checked) : '–' }}</td>
                            <td class="n">{{ $s->serious_issues !== null ? number_format($s->serious_issues) : '–' }}</td>
                            <td class="n faint" title="{{ $s->created_at->toDayDateTimeString() }}">{{ $s->created_at->diffForHumans() }}</td>
                        </tr>
                    @endforeach
                </tbody>
            </table>
        </div>
    @endif
@endsection
