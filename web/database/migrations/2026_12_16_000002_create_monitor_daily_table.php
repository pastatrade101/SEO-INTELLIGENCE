<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

/*
 * One row per monitor per local day, written the day after from the engine's
 * checks. The engine prunes raw checks after 90 days; these rows keep the
 * monthly reports' history for as long as the site is watched.
 */
return new class extends Migration
{
    public function up(): void
    {
        Schema::create('monitor_daily', function (Blueprint $table) {
            $table->id();
            $table->foreignId('client_site_id')->constrained()->cascadeOnDelete();
            $table->uuid('monitor_id');
            $table->string('kind', 20);
            $table->date('day');
            $table->unsignedInteger('checks')->default(0);
            $table->unsignedInteger('up')->default(0);
            $table->unsignedInteger('degraded')->default(0);
            $table->unsignedInteger('down')->default(0);
            $table->unsignedInteger('downtime_minutes')->default(0);
            $table->unsignedInteger('latency_avg_ms')->nullable();
            $table->unsignedInteger('latency_p50_ms')->nullable();
            $table->unsignedInteger('latency_p95_ms')->nullable();
            $table->timestamps();
            $table->unique(['monitor_id', 'day']);
            $table->index(['client_site_id', 'day']);
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('monitor_daily');
    }
};
