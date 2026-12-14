{{-- The monthly report to the client; the PDF is attached. Reply-To is the admin. --}}
@extends('emails.layout')

@section('body')
    <tr>
        <td class="px" style="padding:34px 36px 0;font-family:{{ $font }};">
            <p style="margin:0;font-size:12px;line-height:16px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#9a4f00;">Website report · {{ $v->monthLabel() }}</p>
            <h1 class="h1" style="margin:10px 0 0;font-size:27px;line-height:34px;font-weight:700;letter-spacing:-.01em;color:#12151b;">{{ $v->domain() }}</h1>
            <p style="margin:16px 0 0;font-size:15px;line-height:24px;color:#4a4d53;">{{ $greeting }}</p>
            <p style="margin:10px 0 0;font-size:15px;line-height:24px;color:#12151b;">{{ $v->summary() }}</p>
        </td>
    </tr>
    <tr>
        <td class="px" style="padding:22px 36px 0;font-family:{{ $font }};">
            <table role="presentation" class="stack" width="100%" cellpadding="0" cellspacing="0" border="0">
                <tr>
                    @foreach ($tiles as $t)
                        <td class="btn-cell" width="33%" style="padding:0 {{ $loop->last ? '0' : '8px' }} 0 0;vertical-align:top;">
                            <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="border-radius:10px;background:#f6f3ee;">
                                <tr><td style="padding:14px 14px 13px;">
                                    <p style="margin:0;font-size:11px;line-height:14px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#6b6e74;">{{ $t['label'] }}</p>
                                    <p style="margin:6px 0 0;font-size:24px;line-height:28px;font-weight:700;color:#12151b;">{{ $t['value'] }}<span style="font-size:13px;font-weight:400;color:#6b6e74;">{{ $t['unit'] }}</span></p>
                                    <p style="margin:4px 0 0;font-size:12px;line-height:17px;color:#6b6e74;">{{ $t['note'] }}</p>
                                </td></tr>
                            </table>
                        </td>
                    @endforeach
                </tr>
            </table>
        </td>
    </tr>
    @if (filled($r->work_notes))
        <tr>
            <td class="px" style="padding:24px 36px 0;font-family:{{ $font }};">
                <p style="margin:0 0 6px;font-size:12px;line-height:16px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#6b6e74;">Work done this month</p>
                <p style="margin:0;font-size:14px;line-height:22px;color:#12151b;">{!! nl2br(e($r->work_notes)) !!}</p>
            </td>
        </tr>
    @endif
    <tr>
        <td class="px" style="padding:24px 36px 34px;font-family:{{ $font }};">
            <p style="margin:0;font-size:14px;line-height:22px;color:#4a4d53;">The full report for {{ $v->monthLabel() }} is attached as a PDF: day-by-day uptime, renewal dates, your SEO Health score and what to fix next.</p>
            @if ($whatsapp)
                <p style="margin:12px 0 0;font-size:14px;line-height:22px;color:#4a4d53;">Questions? Reply to this e-mail or message on <a href="{{ $whatsapp['href'] }}" style="color:#9a4f00;white-space:nowrap;">WhatsApp {{ $whatsapp['text'] }}</a>.</p>
            @else
                <p style="margin:12px 0 0;font-size:14px;line-height:22px;color:#4a4d53;">Questions? Just reply to this e-mail.</p>
            @endif
            <p style="margin:18px 0 0;font-size:14px;line-height:22px;color:#12151b;">Kind regards,<br><strong>{{ $who }}</strong><br><a href="{{ $brand['url'] }}" style="color:#6b6e74;text-decoration:none;">{{ $brand['url_label'] }}</a></p>
        </td>
    </tr>
@endsection

@section('footer')
    You receive this report because {{ $r->site->client->name }} has a website care plan for {{ $v->domain() }}. To change who receives it, reply to this e-mail.
@endsection
