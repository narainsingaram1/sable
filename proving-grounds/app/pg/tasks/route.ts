import { NextResponse } from "next/server";
import { publicTasks } from "@/lib/tasks.ts";

export async function GET() {
  return NextResponse.json({ tasks: publicTasks() });
}
