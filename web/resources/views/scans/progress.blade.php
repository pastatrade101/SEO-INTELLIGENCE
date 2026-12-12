@extends('layouts.app', ['title' => 'Checking '.$scan->host])

@section('content')
    <div class="prog" data-progress
         data-status-url="{{ route('scans.status', $scan) }}"
         data-results-url="{{ route('scans.results', $scan) }}"
         data-poll="{{ $poll }}">
        <div class="prog-head">
            <h1>Checking <span class="mono">{{ $scan->host }}</span></h1>
            <p class="res-meta">Up to {{ number_format($scan->max_pages) }} pages · started at {{ $scan->created_at->format("H:i") }} UTC. You can leave this page; the check keeps running.</p>
        </div>

        <div class="prog-grid">
            <section aria-label="Progress">
                <div class="bar-row">
                    <span class="bar-pct" data-pct>0%</span>
                </div>
                <div class="track" role="progressbar" aria-label="Check progress" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0" data-track>
                    <div class="fill" data-fill></div>
                </div>
                <p class="bar-headline" aria-live="polite" data-headline>Starting…</p>

                <ol class="steps" data-steps>
                    @foreach ($steps as $key => $label)
                        <li class="step" data-step="{{ $key }}" data-state="{{ $loop->first ? 'current' : 'todo' }}">
                            <span class="step-mark" aria-hidden="true">
                                <svg viewBox="0 0 12 12" fill="none"><path d="M2.5 6.2l2.3 2.3 4.7-5" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>
                            </span>
                            <div>
                                <div class="step-label">{{ $label }}</div>
                                <div class="step-detail" data-detail></div>
                            </div>
                        </li>
                    @endforeach
                </ol>

                <div class="notice" data-error hidden role="alert"></div>
                <div class="no-print" style="margin-top:28px; display:flex; gap:10px; flex-wrap:wrap">
                    <form method="post" action="{{ route('scans.cancel', $scan) }}" data-cancel>
                        @csrf
                        <button class="btn btn-quiet btn-small" type="submit">Stop the check</button>
                    </form>
                    <a class="btn btn-quiet btn-small" href="{{ route('home') }}" data-new hidden>Check another site</a>
                    <form method="post" action="{{ route('scans.again', $scan) }}" data-again hidden>
                        @csrf
                        <button class="btn btn-primary btn-small" type="submit">Try again</button>
                    </form>
                </div>
            </section>

            <aside class="live" aria-label="Live activity">
                <h2><span class="pulse" aria-hidden="true"></span> Live</h2>
                <dl class="counts">
                    <div><dt>Found</dt><dd data-count="found">0</dd></div>
                    <div><dt>Checked</dt><dd data-count="checked">0</dd></div>
                    <div><dt>No answer</dt><dd data-count="failed">0</dd></div>
                    <div><dt>Skipped</dt><dd data-count="skipped">0</dd></div>
                </dl>
                <ul class="feed" data-feed>
                    <li class="feed-empty">Pages appear here as they are checked.</li>
                </ul>
            </aside>
        </div>
    </div>
@endsection
