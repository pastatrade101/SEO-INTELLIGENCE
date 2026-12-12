@extends('layouts.app', ['title' => $scan->host])

@section('content')
    <div class="narrow">
        <h1 class="prog-head" style="font-size:2rem; font-weight:650">Results for <span class="mono">{{ $scan->host }}</span> aren't available</h1>
        <p class="notice">{{ $message }}</p>
        <p style="margin-top:20px"><a class="btn btn-quiet" href="{{ route('scans.results', $scan) }}">Try again</a></p>
    </div>
@endsection
