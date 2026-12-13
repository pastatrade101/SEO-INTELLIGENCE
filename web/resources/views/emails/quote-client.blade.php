{{-- The confirmation the person who asked receives. Reply-To is the owner. --}}
@extends('emails.layout')

@section('body')
    <tr>
        <td class="px" style="padding:34px 36px 0;font-family:{{ $font }};">
            <p style="margin:0;font-size:12px;line-height:16px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#9a4f00;">Request received</p>
            <h1 class="h1" style="margin:10px 0 0;font-size:27px;line-height:34px;font-weight:700;letter-spacing:-.01em;color:#12151b;">Thanks, {{ $firstName }}. Your request is in.</h1>
            <p style="margin:12px 0 0;font-size:15px;line-height:24px;color:#4a4d53;">{{ $who }} will look at your report for <strong style="color:#12151b;">{{ $q->host }}</strong> and reply with a free quote{{ $replyTime ? ' '.$replyTime : '' }}. Your report goes with the request, so there is nothing more to explain.</p>
        </td>
    </tr>

    {{-- What happens next --}}
    <tr>
        <td class="px" style="padding:28px 36px 0;font-family:{{ $font }};">
            <p style="margin:0 0 6px;font-size:12px;line-height:16px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#6b6e74;">What happens next</p>
            <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0">
                @foreach ($steps as $n => [$title, $text])
                    <tr>
                        <td width="40" style="padding:12px 0 0;vertical-align:top;">
                            <span style="display:inline-block;width:28px;height:28px;border-radius:14px;background:{{ $brand['accent'] }};color:#ffffff;font-size:13px;line-height:28px;font-weight:700;text-align:center;">{{ $n + 1 }}</span>
                        </td>
                        <td style="padding:12px 0 0;vertical-align:top;">
                            <p style="margin:0;font-size:15px;line-height:22px;font-weight:600;color:#12151b;">{{ $title }}</p>
                            <p style="margin:2px 0 0;font-size:14px;line-height:22px;color:#4a4d53;">{{ $text }}</p>
                        </td>
                    </tr>
                @endforeach
            </table>
        </td>
    </tr>

    @if (count($q->issues))
        <tr>
            <td class="px" style="padding:28px 36px 0;font-family:{{ $font }};">
                <p style="margin:0 0 4px;font-size:12px;line-height:16px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#6b6e74;">You asked about</p>
                <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0">
                    @foreach ($q->issues as $issue)
                        <tr>
                            <td width="22" style="padding:11px 0;border-bottom:1px solid #eeeae3;vertical-align:top;">
                                <span style="display:inline-block;width:8px;height:8px;margin-top:7px;border-radius:4px;background:{{ $brand['accent'] }};"></span>
                            </td>
                            <td style="padding:11px 12px 11px 0;border-bottom:1px solid #eeeae3;font-size:14px;line-height:22px;color:#12151b;vertical-align:top;">{{ $issue['title'] }}</td>
                            <td align="right" style="padding:11px 0;border-bottom:1px solid #eeeae3;font-size:13px;line-height:22px;color:#6b6e74;white-space:nowrap;vertical-align:top;">{{ $issue['affected'] }} {{ $issue['affected'] === 1 ? 'page' : 'pages' }}</td>
                        </tr>
                    @endforeach
                </table>
            </td>
        </tr>
    @endif

    {{-- Their report --}}
    @if ($reportUrl)
        <tr>
            <td class="px" style="padding:28px 36px 0;font-family:{{ $font }};">
                <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="border:1px solid #eeeae3;border-radius:12px;background:#faf8f4;">
                    <tr>
                        <td style="padding:20px 22px;">
                            <p style="margin:0;font-size:15px;line-height:22px;font-weight:600;color:#12151b;">Your report for {{ $q->host }}</p>
                            <p style="margin:4px 0 0;font-size:14px;line-height:22px;color:#4a4d53;">@if ($keptUntil)Kept until {{ $keptUntil }}, then deleted from our server. Download the PDF to keep a copy.@else Download the PDF to keep a copy.@endif</p>
                            <table role="presentation" class="stack" cellpadding="0" cellspacing="0" border="0" style="margin-top:16px;">
                                <tr>
                                    <td class="btn-cell" style="padding:0 10px 0 0;">
                                        <table role="presentation" cellpadding="0" cellspacing="0" border="0"><tr><td bgcolor="#12151b" style="border-radius:9px;background:#12151b;">
                                            <a href="{{ $reportUrl }}" style="display:inline-block;padding:12px 20px;font-family:{{ $font }};font-size:14px;line-height:20px;font-weight:600;color:#ffffff;text-decoration:none;border-radius:9px;">View your report</a>
                                        </td></tr></table>
                                    </td>
                                    @if ($pdfUrl)
                                        <td class="btn-cell" style="padding:0;">
                                            <table role="presentation" cellpadding="0" cellspacing="0" border="0"><tr><td style="border-radius:9px;border:1px solid #d9d4ca;background:#ffffff;">
                                                <a href="{{ $pdfUrl }}" style="display:inline-block;padding:11px 18px;font-family:{{ $font }};font-size:14px;line-height:20px;font-weight:600;color:#12151b;text-decoration:none;border-radius:9px;">Download PDF</a>
                                            </td></tr></table>
                                        </td>
                                    @endif
                                </tr>
                            </table>
                        </td>
                    </tr>
                </table>
            </td>
        </tr>
    @endif

    {{-- Sign-off --}}
    <tr>
        <td class="px" style="padding:28px 36px 34px;font-family:{{ $font }};">
            @if ($whatsapp)
                <p style="margin:0;font-size:14px;line-height:22px;color:#4a4d53;">Want to add something? Reply to this e-mail or message on <a href="{{ $whatsapp['href'] }}" style="color:#9a4f00;white-space:nowrap;">WhatsApp {{ $whatsapp['text'] }}</a>.</p>
            @else
                <p style="margin:0;font-size:14px;line-height:22px;color:#4a4d53;">Want to add something? Reply to this e-mail.</p>
            @endif
            <p style="margin:18px 0 0;font-size:14px;line-height:22px;color:#12151b;">Kind regards,<br><strong>{{ $who }}</strong><br><a href="{{ $brand['url'] }}" style="color:#6b6e74;text-decoration:none;">{{ $brand['url_label'] }}</a></p>
        </td>
    </tr>
@endsection

@section('footer')
    You are receiving this e-mail because you asked for a quote on SEO Check ({{ $siteHost }}). Your details are used only to reply to you.
@endsection
