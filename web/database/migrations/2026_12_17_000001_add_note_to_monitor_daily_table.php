<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

/**
 * Why a monitor failed on a day (the last failing check's reason), so the
 * monthly report can explain failed form checks.
 */
return new class extends Migration
{
    public function up(): void
    {
        Schema::table('monitor_daily', function (Blueprint $table) {
            $table->string('note', 300)->nullable()->after('latency_p95_ms');
        });
    }

    public function down(): void
    {
        Schema::table('monitor_daily', function (Blueprint $table) {
            $table->dropColumn('note');
        });
    }
};
