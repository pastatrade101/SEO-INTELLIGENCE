<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

/*
 * One report per client site per month (YYYY-MM). metrics freezes the
 * numbers when the report is built, so it prints the same later, after old
 * checks are pruned. Status: building (waiting for its crawl), ready, sent,
 * failed.
 */
return new class extends Migration
{
    public function up(): void
    {
        Schema::create('monthly_reports', function (Blueprint $table) {
            $table->id();
            $table->foreignId('client_site_id')->constrained()->cascadeOnDelete();
            $table->char('month', 7);
            $table->string('status', 12)->default('building');
            $table->uuid('crawl_id')->nullable();
            $table->json('metrics')->nullable();
            $table->text('work_notes')->nullable();
            $table->text('next_notes')->nullable();
            $table->string('error', 500)->nullable();
            $table->boolean('automatic')->default(false);
            $table->timestamp('built_at')->nullable();
            $table->timestamp('ready_notice_at')->nullable();
            $table->timestamp('sent_at')->nullable();
            $table->json('sent_to')->nullable();
            $table->timestamps();
            $table->unique(['client_site_id', 'month']);
            $table->index(['month', 'status']);
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('monthly_reports');
    }
};
