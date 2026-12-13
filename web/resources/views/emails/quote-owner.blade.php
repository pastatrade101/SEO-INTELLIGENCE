{{-- The inquiry, as the owner receives it. Reply-To is the person who asked. --}}
@extends('emails.layout')

@section('body')
    <tr>
        <td class="px" style="padding:34px 36px 0;font-family:{{ $font }};">
            <p style="margin:0;font-size:12px;line-height:16px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#9a4f00;">New quote request</p>
            <h1 class="h1" style="margin:10px 0 0;font-size:27px;line-height:34px;font-weight:700;letter-spacing:-.01em;color:#12151b;">{{ $q->name }} wants help with {{ $q->host }}</h1>
            <p style="margin:12px 0 0;font-size:15px;line-height:24px;color:#4a4d53;">Received {{ $received }}. Reply to this e-mail to answer {{ $firstName }} directly; their report is linked below.</p>
        </td>
    </tr>
    <tr>
        <td class="px" style="padding:22px 36px 0;font-family:{{ $font }};">
            <table role="presentation" class="stack" cellpadding="0" cellspacing="0" border="0">
                <tr>
                    <td class="btn-cell" style="padding:0 10px 0 0;">
                        <table role="presentation" cellpadding="0" cellspacing="0" border="0"><tr><td bgcolor="#12151b" style="border-radius:9px;background:#12151b;">
                            <a href="{{ $replyUrl }}" style="display:inline-block;padding:12px 20px;font-family:{{ $font }};font-size:14px;line-height:20px;font-weight:600;color:#ffffff;text-decoration:none;border-radius:9px;">Reply to {{ $firstName }}</a>
                        </td></tr></table>
                    </td>
                    @if ($whatsappUrl)
                        <td class="btn-cell" style="padding:0 10px 0 0;">
                            <table role="presentation" cellpadding="0" cellspacing="0" border="0"><tr><td style="border-radius:9px;border:1px solid #d9d4ca;background:#ffffff;">
                                <a href="{{ $whatsappUrl }}" style="display:inline-block;padding:11px 18px;font-family:{{ $font }};font-size:14px;line-height:20px;font-weight:600;color:#12151b;text-decoration:none;border-radius:9px;">WhatsApp</a>
                            </td></tr></table>
                        </td>
                    @endif
                    @if ($reportUrl)
                        <td class="btn-cell" style="padding:0;">
                            <table role="presentation" cellpadding="0" cellspacing="0" border="0"><tr><td style="border-radius:9px;border:1px solid #d9d4ca;background:#ffffff;">
                                <a href="{{ $reportUrl }}" style="display:inline-block;padding:11px 18px;font-family:{{ $font }};font-size:14px;line-height:20px;font-weight:600;color:#12151b;text-decoration:none;border-radius:9px;">Open the report</a>
                            </td></tr></table>
                        </td>
                    @endif
                </tr>
            </table>
        </td>
    </tr>

    {{-- Who is asking --}}
    <tr>
        <td class="px" style="padding:28px 36px 0;font-family:{{ $font }};">
            <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="border:1px solid #eeeae3;border-radius:12px;background:#faf8f4;">
                <tr><td colspan="2" style="height:6px;line-height:6px;font-size:0;">&nbsp;</td></tr>
                @foreach ($details as $label => $value)
                    <tr>
                        <td class="dt" width="132" style="padding:10px 0 0 18px;font-size:13px;line-height:20px;color:#6b6e74;vertical-align:top;">{{ $label }}</td>
                        <td class="dd" style="padding:10px 18px 0 0;font-size:14px;line-height:20px;font-weight:600;color:#12151b;vertical-align:top;word-break:break-word;">
                            @if (is_array($value))
                                <a href="{{ $value['href'] }}" style="color:#12151b;text-decoration:underline;text-decoration-color:#d9d4ca;">{{ $value['text'] }}</a>
                            @else
                                {{ $value }}
                            @endif
                        </td>
                    </tr>
                @endforeach
                <tr><td colspan="2" style="height:16px;line-height:16px;font-size:0;">&nbsp;</td></tr>
            </table>
        </td>
    </tr>

    {{-- What the report found --}}
    @if ($stats)
        <tr>
            <td class="px" style="padding:28px 36px 0;font-family:{{ $font }};">
                <p style="margin:0 0 12px;font-size:12px;line-height:16px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#6b6e74;">Their report</p>
                <table role="presentation" class="stack" width="100%" cellpadding="0" cellspacing="0" border="0">
                    <tr>
                        @foreach ($stats as $label => $value)
                            <td class="btn-cell" width="{{ (int) floor(100 / count($stats)) }}%" style="padding:0 {{ $loop->last ? '0' : '10px' }} 0 0;vertical-align:top;">
                                <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="border:1px solid #eeeae3;border-radius:10px;">
                                    <tr><td style="padding:14px 16px;">
                                        <p style="margin:0;font-size:12px;line-height:16px;color:#6b6e74;">{{ $label }}</p>
                                        <p style="margin:6px 0 0;font-size:16px;line-height:22px;font-weight:700;color:#12151b;">{{ $value }}</p>
                                    </td></tr>
                                </table>
                            </td>
                        @endforeach
                    </tr>
                </table>
            </td>
        </tr>
    @endif

    {{-- The problems they picked --}}
    <tr>
        <td class="px" style="padding:28px 36px 0;font-family:{{ $font }};">
            <p style="margin:0 0 4px;font-size:12px;line-height:16px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#6b6e74;">Problems they want fixed{{ count($q->issues) ? ' ('.count($q->issues).')' : '' }}</p>
            @if (count($q->issues))
                <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0">
                    @foreach ($q->issues as $i => $issue)
                        <tr>
                            <td width="30" style="padding:12px 0;border-bottom:1px solid #eeeae3;vertical-align:top;">
                                <span style="display:inline-block;width:22px;height:22px;border-radius:11px;background:#fdf1e2;color:#9a4f00;font-size:11px;line-height:22px;font-weight:700;text-align:center;">{{ $i + 1 }}</span>
                            </td>
                            <td style="padding:12px 12px 12px 0;border-bottom:1px solid #eeeae3;font-size:14px;line-height:22px;color:#12151b;vertical-align:top;">{{ $issue['title'] }}</td>
                            <td align="right" style="padding:12px 0;border-bottom:1px solid #eeeae3;font-size:13px;line-height:22px;color:#6b6e74;white-space:nowrap;vertical-align:top;">{{ $issue['affected'] }} {{ $issue['affected'] === 1 ? 'page' : 'pages' }}</td>
                        </tr>
                    @endforeach
                </table>
            @else
                <p style="margin:8px 0 0;font-size:14px;line-height:22px;color:#4a4d53;">They did not pick specific problems; they want a quote for the report as a whole.</p>
            @endif
        </td>
    </tr>

    @if ($q->message)
        <tr>
            <td class="px" style="padding:28px 36px 0;font-family:{{ $font }};">
                <p style="margin:0 0 10px;font-size:12px;line-height:16px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#6b6e74;">Their note</p>
                <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0">
                    <tr><td style="padding:14px 18px;border-left:3px solid {{ $brand['accent'] }};background:#faf8f4;font-size:14px;line-height:22px;color:#2b2e33;">{!! nl2br(e($q->message)) !!}</td></tr>
                </table>
            </td>
        </tr>
    @endif

    <tr><td style="height:34px;line-height:34px;font-size:0;">&nbsp;</td></tr>
@endsection

@section('footer')
    @if ($keptUntil)
        <strong style="color:#2b2e33;">The report link works until {{ $keptUntil }}.</strong> After that the check is deleted from the server.@if ($pdfUrl) <a href="{{ $pdfUrl }}" style="color:#9a4f00;">Download the PDF</a> to keep a copy.@endif<br><br>
    @endif
    Sent by SEO Check at {{ $siteHost }} when someone asked for a quote from their report.
@endsection
